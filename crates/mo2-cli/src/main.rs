use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::{Args, Parser, Subcommand, ValueEnum};
use mo2_core::{plan_origins, FileTree, Instance, OriginKind, ProfileSnapshot, TreeOptions};
use mo2_formats::{Archives, IniDocument, LoadOrder, LockedOrder, ModList, PluginList};
use serde_json::json;

/// Headless Mod Organizer 2 core (Phase 1).
///
/// Every count is read from the instance at runtime; nothing is hardcoded to a
/// particular mod list.
#[derive(Debug, Parser)]
#[command(name = "mo2", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Show instance and profile statistics.
    Inspect(InspectArgs),
    /// List mods with resolved priorities.
    Mods(ModsArgs),
    /// List plugins in load order.
    Plugins(PluginsArgs),
    /// Merge enabled mods, Data and overwrite, then report file conflicts.
    Conflicts(ConflictsArgs),
    /// Read and rewrite profile files, reporting round-trip differences.
    Roundtrip(RoundtripArgs),
    /// Build virtual Data mappings and launch an executable via USVFS.
    Launch(LaunchArgs),
}

#[derive(Debug, Args)]
struct InstanceArgs {
    /// MO2 instance directory. Defaults to $MO2_INSTANCE, then E:\MO2, then cwd.
    #[arg(long, short = 'i')]
    instance: Option<PathBuf>,

    /// Profile name. Defaults to the profile selected in ModOrganizer.ini.
    #[arg(long, short = 'p')]
    profile: Option<String>,
}

#[derive(Debug, Args)]
struct InspectArgs {
    #[command(flatten)]
    instance: InstanceArgs,

    /// Print machine-readable JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModOrder {
    /// UI order: lowest priority at the top, highest at the bottom.
    Ui,
    /// File order: exactly as stored in modlist.txt (highest first).
    File,
    /// Highest priority first.
    Priority,
}

#[derive(Debug, Args)]
struct ModsArgs {
    #[command(flatten)]
    instance: InstanceArgs,

    #[arg(long, value_enum, default_value = "ui")]
    order: ModOrder,

    /// Maximum rows to print. 0 = all.
    #[arg(long, default_value_t = 20)]
    limit: usize,

    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct PluginsArgs {
    #[command(flatten)]
    instance: InstanceArgs,

    /// Maximum rows to print. 0 = all.
    #[arg(long, default_value_t = 20)]
    limit: usize,

    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct ConflictsArgs {
    #[command(flatten)]
    instance: InstanceArgs,

    /// Only conflicts involving this mod (case-insensitive name).
    #[arg(long = "mod")]
    mod_name: Option<String>,

    /// Also show files that only shadow the game's Data directory.
    #[arg(long)]
    include_data: bool,

    /// Do not scan the game's Data directory (faster, but no vanilla origins).
    #[arg(long)]
    no_data: bool,

    /// Override the game Data directory.
    #[arg(long)]
    data: Option<PathBuf>,

    /// Maximum conflict rows to print. 0 = all.
    #[arg(long, default_value_t = 50)]
    limit: usize,

    /// Suppress progress output on stderr.
    #[arg(long)]
    quiet: bool,

    #[arg(long)]
    json: bool,
}

#[derive(Debug, Args)]
struct RoundtripArgs {
    #[command(flatten)]
    instance: InstanceArgs,
}

#[derive(Debug, Args)]
struct LaunchArgs {
    #[command(flatten)]
    instance: InstanceArgs,
    #[arg(long)]
    exe: PathBuf,
    #[arg(long)]
    args: Option<String>,
    #[arg(long)]
    cwd: Option<PathBuf>,
    #[arg(long, default_value = "usvfs_x64.dll")]
    usvfs_dll: PathBuf,
}

fn main() -> Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::Inspect(args) => inspect(args),
        Command::Mods(args) => mods(args),
        Command::Plugins(args) => plugins(args),
        Command::Conflicts(args) => conflicts(args),
        Command::Roundtrip(args) => roundtrip(args),
        Command::Launch(args) => launch(args),
    }
}

fn resolve_instance(arg: Option<PathBuf>) -> PathBuf {
    if let Some(path) = arg {
        return path;
    }
    if let Ok(value) = std::env::var("MO2_INSTANCE") {
        if !value.trim().is_empty() {
            return PathBuf::from(value);
        }
    }
    let fallback = PathBuf::from(r"E:\MO2");
    if fallback.is_dir() {
        return fallback;
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

fn open(args: &InstanceArgs) -> Result<(Instance, ProfileSnapshot)> {
    let instance = Instance::open(resolve_instance(args.instance.clone()))?;
    let name = match &args.profile {
        Some(name) => name.clone(),
        None => instance.default_profile()?,
    };
    let snapshot = ProfileSnapshot::load(instance.profile(&name)?)?;
    Ok((instance, snapshot))
}

fn inspect(args: InspectArgs) -> Result<()> {
    let (instance, snapshot) = open(&args.instance)?;
    let stats = snapshot.stats();

    let on_disk = instance.mods_on_disk()?;
    let disk_set: HashSet<String> = on_disk.iter().map(|n| n.to_ascii_lowercase()).collect();
    let file_set: HashSet<String> = snapshot
        .mods
        .entries
        .iter()
        .map(|e| e.name.to_ascii_lowercase())
        .collect();

    let mods_in_modlist = snapshot
        .mods
        .entries
        .iter()
        .filter(|e| disk_set.contains(&e.name.to_ascii_lowercase()))
        .count();

    let not_in_modlist: Vec<&String> = on_disk
        .iter()
        .filter(|name| !file_set.contains(&name.to_ascii_lowercase()))
        .collect();

    if args.json {
        let payload = json!({
            "instance": instance.root().display().to_string(),
            "profile": snapshot.paths.name,
            "profile_dir": snapshot.paths.dir.display().to_string(),
            "mods_on_disk": on_disk.len(),
            "mods_in_modlist": mods_in_modlist,
            "mods_not_in_modlist": not_in_modlist,
            "stats": stats,
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    println!("Инстанс: {}", instance.root().display());
    println!(
        "Профиль: {} ({})",
        snapshot.paths.name,
        snapshot.paths.dir.display()
    );
    println!("Модов на диске: {}", on_disk.len());
    println!(
        "Модов в modlist: {} (найдено на диске: {})",
        stats.mods_total, mods_in_modlist
    );
    println!("  включено: {}", stats.mods_enabled);
    println!("  выключено: {}", stats.mods_disabled);
    println!("  foreign: {}", stats.mods_foreign);
    println!("  разделителей: {}", stats.mods_separators);
    println!("  нет в modlist: {}", not_in_modlist.len());
    println!(
        "Плагинов в plugins.txt: {} (активных: {}, неактивных: {})",
        stats.plugins_total, stats.plugins_active, stats.plugins_inactive
    );
    println!("Записей в loadorder.txt: {}", stats.load_order_total);
    println!("Архивов: {}", stats.archives_total);
    println!("Заблокированных плагинов: {}", stats.locked_plugins);

    if !not_in_modlist.is_empty() {
        println!();
        println!("Не в modlist (первые 10):");
        for name in not_in_modlist.iter().take(10) {
            println!("  {name}");
        }
    }

    Ok(())
}

fn mods(args: ModsArgs) -> Result<()> {
    let (_, snapshot) = open(&args.instance)?;
    let mut mods = snapshot.resolved_mods();

    match args.order {
        ModOrder::Ui => mods.sort_by_key(|m| m.priority),
        ModOrder::File => {}
        ModOrder::Priority => mods.sort_by_key(|m| std::cmp::Reverse(m.priority)),
    }

    let total = mods.len();
    if args.limit > 0 {
        mods.truncate(args.limit);
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&mods)?);
        return Ok(());
    }

    println!("{:>8}  {:<8}  name", "priority", "state");
    for m in &mods {
        println!("{:>8}  {:<8}  {}", m.priority, m.state, m.name);
    }
    if args.limit > 0 && total > args.limit {
        println!("... показано {} из {}", args.limit, total);
    }

    Ok(())
}

fn plugins(args: PluginsArgs) -> Result<()> {
    let (_, snapshot) = open(&args.instance)?;
    let mut order = snapshot.load_order_with_state();

    let total = order.len();
    if args.limit > 0 {
        order.truncate(args.limit);
    }

    if args.json {
        println!("{}", serde_json::to_string_pretty(&order)?);
        return Ok(());
    }

    println!("  index  a  name");
    for entry in &order {
        let marker = if entry.implicit {
            '~'
        } else if entry.active {
            '*'
        } else {
            ' '
        };
        println!("{:>5}  {} {}", entry.index, marker, entry.name);
    }
    println!("(* активен, ~ официальный/неявный, пусто — выключен)");
    if args.limit > 0 && total > args.limit {
        println!("... показано {} из {}", args.limit, total);
    }

    Ok(())
}

fn conflicts(args: ConflictsArgs) -> Result<()> {
    let (instance, snapshot) = open(&args.instance)?;

    let options = TreeOptions {
        include_data: !args.no_data,
        data_dir: args.data,
        include_new_mods: true,
    };
    let specs = plan_origins(&instance, &snapshot, &options)?;
    if specs.is_empty() {
        anyhow::bail!("нечего сканировать: не найдено ни одного источника");
    }

    if !args.quiet {
        eprintln!("Источников: {}", specs.len());
    }

    let total_origins = specs.len();
    let tree = FileTree::build(&specs, |progress| {
        if !args.quiet && (progress.done == total_origins || progress.done % 200 == 0) {
            eprintln!(
                "  {}/{} — {} ({} файлов)",
                progress.done, progress.total, progress.current, progress.files
            );
        }
        true
    })?
    .expect("CLI never cancels the build");

    let summary = tree.summary();
    let mod_origin = match &args.mod_name {
        Some(name) => Some(
            tree.origin_by_name(name)
                .ok_or_else(|| anyhow::anyhow!("мод не найден: {name}"))?,
        ),
        None => None,
    };

    let mut rows = match mod_origin {
        Some(origin) => tree.conflicts_for(origin, args.include_data),
        None => tree.conflicts(args.include_data),
    };
    let rows_total = rows.len();
    if args.limit > 0 {
        rows.truncate(args.limit);
    }

    if args.json {
        let mod_summary = mod_origin.and_then(|origin| {
            let name = &tree.origins[origin as usize].name;
            summary
                .mods
                .iter()
                .find(|entry| entry.name.eq_ignore_ascii_case(name))
        });

        let payload = json!({
            "summary": summary,
            "mod": mod_summary,
            "conflicts_total": rows_total,
            "conflicts": rows
                .iter()
                .map(|row| json!({
                    "path": row.path,
                    "mod_count": row.mod_count,
                    "origins": tree.describe(row),
                }))
                .collect::<Vec<_>>(),
        });
        println!("{}", serde_json::to_string_pretty(&payload)?);
        return Ok(());
    }

    println!("Источников: {}", summary.origins);
    println!("Каталогов: {}", summary.dirs);
    println!("Файлов: {}", summary.files);
    println!("Ошибок обхода: {}", summary.walk_errors);
    println!("Файлов с 2+ источниками: {}", summary.conflicting_files);
    println!("Конфликтов между модами: {}", summary.mod_conflicting_files);
    println!(
        "Модов с конфликтами: {}",
        summary
            .mods
            .iter()
            .filter(|entry| entry.overwrites > 0 || entry.overwritten > 0)
            .count()
    );
    println!("Избыточных модов: {}", summary.redundant_mods);

    if let Some(origin) = mod_origin {
        let name = &tree.origins[origin as usize].name;
        if let Some(entry) = summary
            .mods
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
        {
            println!();
            println!(
                "Мод: {} (priority {}, files {}, wins {}, overwrites {}, overwritten {}, state {:?})",
                entry.name,
                entry.priority,
                entry.files,
                entry.wins,
                entry.overwrites,
                entry.overwritten,
                entry.state
            );
        }
    }

    println!();
    if rows.is_empty() {
        println!("Конфликтов нет.");
        return Ok(());
    }

    for row in &rows {
        println!("{}", row.path);
        for (index, origin) in tree.describe(row).iter().enumerate() {
            let marker = if index == 0 { '>' } else { '<' };
            let kind = match origin.kind {
                OriginKind::Data => " [data]",
                OriginKind::Overwrite => " [overwrite]",
                OriginKind::Mod => "",
            };
            println!(
                "  {} {}{} (priority {})",
                marker, origin.name, kind, origin.priority
            );
        }
    }

    if args.limit > 0 && rows_total > args.limit {
        println!(
            "... показано {} из {} (--limit 0 — показать все)",
            args.limit, rows_total
        );
    }

    Ok(())
}

fn launch(args: LaunchArgs) -> Result<()> {
    let (instance, snapshot) = open(&args.instance)?;
    anyhow::ensure!(args.exe.is_file(), "exe not found: {}", args.exe.display());
    let mappings = mo2_vfs::build_profile_mappings(instance.root(), &snapshot.paths.name)?;
    anyhow::ensure!(
        !mappings.is_empty(),
        "no virtual Data mappings were generated"
    );
    let cwd = args.cwd.unwrap_or_else(|| {
        args.exe
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    let code = mo2_vfs::launch(
        &args.usvfs_dll,
        &format!("mo2-rust-{}", snapshot.paths.name),
        &mappings,
        &args.exe,
        args.args.as_deref().unwrap_or_default(),
        &cwd,
    )?;
    if code != 0 {
        anyhow::bail!("Запущенная программа завершилась с кодом {code}");
    }
    println!("Процесс завершился с кодом {code}");
    Ok(())
}

fn roundtrip(args: RoundtripArgs) -> Result<()> {
    let (_, snapshot) = open(&args.instance)?;
    let dir = &snapshot.paths.dir;

    let mut failures = 0usize;

    failures += check("modlist.txt", &dir.join("modlist.txt"), |text| {
        ModList::parse(text)
            .map(|value| (value.to_string(), value.entries.len()))
            .map_err(|e| e.to_string())
    })?;

    failures += check("plugins.txt", &dir.join("plugins.txt"), |text| {
        let value = PluginList::parse(text);
        Ok((value.to_string(), value.entries.len()))
    })?;

    failures += check("loadorder.txt", &dir.join("loadorder.txt"), |text| {
        let value = LoadOrder::parse(text);
        Ok((value.to_string(), value.plugins.len()))
    })?;

    failures += check("archives.txt", &dir.join("archives.txt"), |text| {
        let value = Archives::parse(text);
        Ok((value.to_string(), value.entries.len()))
    })?;

    failures += check("lockedorder.txt", &dir.join("lockedorder.txt"), |text| {
        let value = LockedOrder::parse(text);
        Ok((value.to_string(), value.entries.len()))
    })?;

    for ini in [
        "settings.ini",
        "initweaks.ini",
        "skyrim.ini",
        "skyrimprefs.ini",
        "skyrimcustom.ini",
    ] {
        failures += check(ini, &dir.join(ini), |text| {
            let value = IniDocument::parse(text);
            Ok((value.to_string(), value.sections.len()))
        })?;
    }

    if failures > 0 {
        anyhow::bail!("{failures} file(s) failed the round-trip check");
    }
    println!("Все файлы прошли round-trip.");
    Ok(())
}

/// Read `path`, run `convert`, compare the result with the original.
///
/// Returns 1 on mismatch, 0 on success or skip. Missing files are skipped.
fn check<F>(label: &str, path: &Path, convert: F) -> Result<usize>
where
    F: FnOnce(&str) -> std::result::Result<(String, usize), String>,
{
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            println!("{label}: пропущен (нет файла)");
            return Ok(0);
        }
        Err(error) => return Err(error.into()),
    };

    let original = String::from_utf8_lossy(&bytes);
    let (rewritten, count) = match convert(&original) {
        Ok(value) => value,
        Err(message) => {
            println!("{label}: ОШИБКА ПАРСИНГА: {message}");
            return Ok(1);
        }
    };

    if normalize(&original) == normalize(&rewritten) {
        println!("{label}: OK ({count})");
        Ok(0)
    } else {
        println!("{label}: РАСХОЖДЕНИЕ");
        if let Some((line, before, after)) = first_diff(&original, &rewritten) {
            println!("  строка {line}:");
            println!("    было:  {before:?}");
            println!("    стало: {after:?}");
        } else {
            println!("  отличается только завершающий перевод строки");
        }
        Ok(1)
    }
}

fn normalize(text: &str) -> &str {
    text.trim_end_matches(['\r', '\n'])
}

fn first_diff(a: &str, b: &str) -> Option<(usize, String, String)> {
    for (index, (left, right)) in a.lines().zip(b.lines()).enumerate() {
        if left != right {
            return Some((index + 1, left.to_string(), right.to_string()));
        }
    }

    let left_count = a.lines().count();
    let right_count = b.lines().count();
    if left_count != right_count {
        let line = left_count.min(right_count) + 1;
        let left = a.lines().nth(line - 1).unwrap_or("").to_string();
        let right = b.lines().nth(line - 1).unwrap_or("").to_string();
        return Some((line, left, right));
    }

    None
}
