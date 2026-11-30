//! Minimal read-only GUI for a Mod Organizer 2 profile.
//!
//! Phase 4 is a full UI; this is a vertical slice: open an instance, show the
//! mod list in UI order and the plugin load order, with live statistics.

use std::collections::HashSet;
use std::path::PathBuf;

use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread;

use anyhow::{Context, Result};
use eframe::egui;
use mo2_core::{
    plan_origins, ConflictRow, FileTree, Instance, OriginKind, PluginOrderEntry, ProfileSnapshot,
    ProfileStats, ResolvedMod, TreeOptions, TreeProgress, TreeSummary,
};

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 820.0])
            .with_min_inner_size([900.0, 560.0])
            .with_title("mo2-rust — просмотр профиля"),
        ..Default::default()
    };

    eframe::run_native(
        "mo2-rust",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Mods,
    Plugins,
    Conflicts,
    Executables,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ConflictFilter {
    All,
    ModsOnly,
}

struct Loaded {
    instance_root: PathBuf,
    profile: String,
    mods: Vec<ResolvedMod>,
    plugins: Vec<PluginOrderEntry>,
    stats: ProfileStats,
    mods_on_disk: usize,
    mods_in_modlist: usize,
    not_in_modlist: Vec<String>,
    conflicts_by_mod: std::collections::HashMap<String, (usize, usize)>,
}

struct ConflictData {
    tree: FileTree,
    summary: TreeSummary,
    rows: Vec<ConflictRow>,
}

enum ConflictMessage {
    Progress(TreeProgress),
    Finished(Result<ConflictData, String>),
}

struct App {
    instance_path: String,
    profile_name: String,
    loaded: Option<Loaded>,
    conflicts: Option<ConflictData>,
    error: Option<String>,
    status: String,
    tab: Tab,
    filter: String,
    conflict_filter: ConflictFilter,
    include_data: bool,
    building_conflicts: bool,
    progress: Option<TreeProgress>,
    conflict_rx: Option<Receiver<ConflictMessage>>,
    selected_mod: Option<String>,
    executables: Vec<Executable>,
    executable_name: String,
    executable_path: String,
    executable_args: String,
    executable_cwd: String,
    executable_rx: Option<Receiver<Result<String, String>>>,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Executable {
    name: String,
    path: String,
    args: String,
    cwd: String,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        cc.egui_ctx.set_visuals(egui::Visuals::dark());

        let instance_path = std::env::var("MO2_INSTANCE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                let fallback = PathBuf::from(r"E:\MO2");
                if fallback.is_dir() {
                    fallback.display().to_string()
                } else {
                    String::new()
                }
            });

        let mut app = Self {
            instance_path,
            profile_name: String::new(),
            loaded: None,
            conflicts: None,
            error: None,
            status: String::new(),
            tab: Tab::Mods,
            filter: String::new(),
            conflict_filter: ConflictFilter::All,
            include_data: false,
            building_conflicts: false,
            progress: None,
            conflict_rx: None,
            selected_mod: None,
            executables: Vec::new(),
            executable_name: String::new(),
            executable_path: String::new(),
            executable_args: String::new(),
            executable_cwd: String::new(),
            executable_rx: None,
        };

        if !app.instance_path.is_empty() {
            app.load();
        }

        app
    }

    fn load(&mut self) {
        self.status = "Загрузка...".to_string();
        self.conflicts = None;
        self.progress = None;
        match Self::try_load(&self.instance_path, &self.profile_name) {
            Ok(loaded) => {
                self.status = format!(
                    "Загружен профиль {}: {} строк модов, {} плагинов",
                    loaded.profile, loaded.stats.mods_total, loaded.stats.plugins_total
                );
                self.loaded = Some(loaded);
                self.load_executables();
                self.error = None;
            }
            Err(error) => {
                self.loaded = None;
                self.error = Some(format!("{error:#}"));
                self.status.clear();
            }
        }
    }

    fn try_load(instance_path: &str, profile_name: &str) -> Result<Loaded> {
        let instance = Instance::open(PathBuf::from(instance_path.trim()))
            .with_context(|| format!("не удалось открыть инстанс: {}", instance_path.trim()))?;

        let profile = if profile_name.trim().is_empty() {
            instance.default_profile()?
        } else {
            profile_name.trim().to_string()
        };

        let snapshot = ProfileSnapshot::load(instance.profile(&profile)?)?;
        let stats = snapshot.stats();
        let mut mods = snapshot.resolved_mods();
        mods.sort_by_key(|m| m.priority);
        let plugins = snapshot.load_order_with_state();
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

        let not_in_modlist: Vec<String> = on_disk
            .iter()
            .filter(|name| !file_set.contains(&name.to_ascii_lowercase()))
            .cloned()
            .collect();

        Ok(Loaded {
            instance_root: instance.root().to_path_buf(),
            profile,
            mods,
            plugins,
            stats,
            mods_on_disk: on_disk.len(),
            mods_in_modlist,
            not_in_modlist,
            conflicts_by_mod: std::collections::HashMap::new(),
        })
    }

    fn build_conflicts(&mut self, ctx: &egui::Context) {
        if self.building_conflicts {
            return;
        }
        let Some(loaded) = &self.loaded else {
            return;
        };
        let root = loaded.instance_root.clone();
        let profile = loaded.profile.clone();
        let include_data = self.include_data;
        let (tx, rx) = mpsc::channel();

        self.building_conflicts = true;
        self.error = None;
        self.progress = None;
        self.conflicts = None;
        self.conflict_rx = Some(rx);
        self.status = "Строю дерево файлов и ищу конфликты…".to_string();

        let ctx = ctx.clone();
        thread::spawn(move || {
            let progress_tx = tx.clone();
            let result = Self::try_build_conflicts(&root, &profile, include_data, |progress| {
                let _ = progress_tx.send(ConflictMessage::Progress(progress.clone()));
                ctx.request_repaint();
            })
            .map_err(|error| format!("{error:#}"));
            let _ = tx.send(ConflictMessage::Finished(result));
            ctx.request_repaint();
        });
    }

    fn poll_conflicts(&mut self) {
        let Some(rx) = &self.conflict_rx else {
            return;
        };
        loop {
            match rx.try_recv() {
                Ok(ConflictMessage::Progress(progress)) => self.progress = Some(progress),
                Ok(ConflictMessage::Finished(Ok(data))) => {
                    self.status = format!(
                        "Построено: {} файлов, {} конфликтов между модами",
                        data.summary.files, data.summary.mod_conflicting_files
                    );
                    if let Some(loaded) = &mut self.loaded {
                        loaded.conflicts_by_mod.clear();
                        for entry in &data.summary.mods {
                            loaded.conflicts_by_mod.insert(
                                entry.name.to_lowercase(),
                                (entry.overwrites, entry.overwritten),
                            );
                        }
                    }
                    self.conflicts = Some(data);
                    self.building_conflicts = false;
                    self.conflict_rx = None;
                    return;
                }
                Ok(ConflictMessage::Finished(Err(error))) => {
                    self.error = Some(error);
                    self.status.clear();
                    self.building_conflicts = false;
                    self.conflict_rx = None;
                    return;
                }
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.error = Some("Поток построения дерева завершился без результата".into());
                    self.building_conflicts = false;
                    self.conflict_rx = None;
                    return;
                }
            }
        }
    }

    fn try_build_conflicts(
        root: &std::path::Path,
        profile: &str,
        include_data: bool,
        mut on_progress: impl FnMut(&TreeProgress),
    ) -> Result<ConflictData> {
        let instance = Instance::open(root.to_path_buf())?;
        let snapshot = ProfileSnapshot::load(instance.profile(profile)?)?;
        let options = if include_data {
            TreeOptions::with_data()
        } else {
            TreeOptions::without_data()
        };
        let specs = plan_origins(&instance, &snapshot, &options)?;
        if specs.is_empty() {
            anyhow::bail!("не найдено источников для построения дерева");
        }

        let tree = FileTree::build(&specs, |progress| {
            on_progress(progress);
            true
        })?
        .ok_or_else(|| anyhow::anyhow!("построение дерева отменено"))?;
        let summary = tree.summary();
        let rows = tree.conflicts(false);
        Ok(ConflictData { tree, summary, rows })
    }

    fn draw_top(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("controls").show(ui, |ui| {
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label("Инстанс:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.instance_path)
                        .desired_width(420.0)
                        .hint_text(r"E:\MO2"),
                );
                ui.label("Профиль:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.profile_name)
                        .desired_width(150.0)
                        .hint_text("auto"),
                );
                if ui.button("Загрузить").clicked() {
                    self.load();
                }
                if ui.button("Обновить").clicked() {
                    self.load();
                }
            });

            if let Some(loaded) = &self.loaded {
                ui.add_space(2.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Профиль: {}", loaded.profile));
                    ui.separator();
                    ui.label(format!(
                        "Моды: {} (вкл {}, выкл {}, foreign {}, разделителей {})",
                        loaded.stats.mods_total,
                        loaded.stats.mods_enabled,
                        loaded.stats.mods_disabled,
                        loaded.stats.mods_foreign,
                        loaded.stats.mods_separators
                    ));
                    ui.separator();
                    ui.label(format!(
                        "Плагины: {} / {}",
                        loaded.stats.plugins_active, loaded.stats.plugins_total
                    ));
                    ui.separator();
                    ui.label(format!("loadorder: {}", loaded.stats.load_order_total));
                    ui.separator();
                    ui.label(format!("архивы: {}", loaded.stats.archives_total));
                    ui.separator();
                    ui.label(format!(
                        "на диске: {} (в modlist {})",
                        loaded.mods_on_disk, loaded.mods_in_modlist
                    ));
                });
            }
            ui.add_space(6.0);
        });
    }

    fn draw_bottom(&self, ui: &mut egui::Ui) {
        egui::Panel::bottom("status").show(ui, |ui| {
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if let Some(loaded) = &self.loaded {
                    ui.label(loaded.instance_root.display().to_string());
                    ui.separator();
                    ui.label(&loaded.profile);
                } else {
                    ui.label(&self.status);
                }
            });
            ui.add_space(2.0);
        });
    }

    fn draw_conflicts(
        ui: &mut egui::Ui,
        data: &ConflictData,
        filter: &str,
        mode: ConflictFilter,
        selected_mod: Option<&str>,
    ) {
        let filtered: Vec<&ConflictRow> = data
            .rows
            .iter()
            .filter(|row| {
                (mode == ConflictFilter::All || row.mod_count >= 2)
                    && selected_mod.is_none_or(|selected| {
                        row.origins.iter().any(|origin| {
                            data.tree.origins[*origin as usize]
                                .name
                                .eq_ignore_ascii_case(selected)
                        })
                    })
                    && (filter.is_empty()
                        || row.path.to_lowercase().contains(filter)
                        || row.origins.iter().any(|origin| {
                            data.tree.origins[*origin as usize]
                                .name
                                .to_lowercase()
                                .contains(filter)
                        }))
            })
            .collect();
        let descriptions: Vec<_> = filtered.iter().map(|row| data.tree.describe(row)).collect();

        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "Файлов: {} · конфликтов между модами: {} · ошибок чтения: {}",
                data.summary.files, data.summary.mod_conflicting_files, data.summary.walk_errors
            ));
            ui.separator();
            ui.label(format!("Показано конфликтов: {}", filtered.len()));
        });
        ui.separator();

        if filtered.is_empty() {
            ui.label("Конфликтов по этому фильтру нет.");
            return;
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (row, origins) in filtered.iter().zip(&descriptions) {
                    egui::CollapsingHeader::new(format!(
                        "{}  ({} источника)",
                        row.path,
                        origins.len()
                    ))
                    .show(ui, |ui| {
                        for origin in origins {
                            let marker = if origin.winner {
                                "ПЕРЕЗАПИСЫВАЕТ"
                            } else {
                                "перезаписан"
                            };
                            let kind = match origin.kind {
                                OriginKind::Data => " [игровые Data]",
                                OriginKind::Overwrite => " [overwrite]",
                                OriginKind::Mod => "",
                            };
                            let color = if origin.winner {
                                egui::Color32::from_rgb(120, 220, 150)
                            } else {
                                egui::Color32::from_rgb(245, 170, 100)
                            };
                            ui.horizontal(|ui| {
                                ui.colored_label(color, if origin.winner { ">" } else { "<" });
                                ui.colored_label(color, origin.name.as_str());
                                ui.label(kind);
                                ui.colored_label(
                                    color,
                                    format!("priority {} · {}", origin.priority, marker),
                                );
                            });
                        }
                    });
                }
            });
    }

    fn draw_mods(
        ui: &mut egui::Ui,
        loaded: &mut Loaded,
        filter: &str,
        selected_mod: &mut Option<String>,
    ) {
        if !loaded.not_in_modlist.is_empty() {
            egui::CollapsingHeader::new(format!("Не в modlist: {}", loaded.not_in_modlist.len()))
                .show(ui, |ui| {
                    for name in &loaded.not_in_modlist {
                        ui.label(name);
                    }
                });
            ui.separator();
        }

        let filtered: Vec<usize> = loaded
            .mods
            .iter()
            .enumerate()
            .filter(|(_, m)| filter.is_empty() || m.name.to_lowercase().contains(filter))
            .map(|(index, _)| index)
            .collect();

        ui.label(format!(
            "Показано {} из {}",
            filtered.len(),
            loaded.mods.len()
        ));
        ui.separator();

        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_height, filtered.len(), |ui, range| {
                for index in range {
                    let name = loaded.mods[filtered[index]].name.clone();
                    let enabled = loaded
                        .mods
                        .iter()
                        .find(|m| m.name == name)
                        .is_some_and(ResolvedMod::enabled);
                    ui.horizontal(|ui| {
                        let mut checked = enabled;
                        if ui.checkbox(&mut checked, "").changed() {
                            if let Some(m) = loaded.mods.iter_mut().find(|m| m.name == name) {
                                m.state = if checked { "enabled" } else { "disabled" }.to_string();
                            }
                        }
                        let m = loaded.mods.iter().find(|m| m.name == name).unwrap();
                        ui.add_sized(
                            [58.0, row_height],
                            egui::Label::new(
                                egui::RichText::new(format!("{:>6}", m.priority)).monospace(),
                            ),
                        );
                        ui.add_sized(
                            [78.0, row_height],
                            egui::Label::new(egui::RichText::new(m.state.as_str()).monospace()),
                        );
                        if m.separator {
                            ui.label(
                                egui::RichText::new(m.name.as_str())
                                    .strong()
                                    .color(egui::Color32::from_rgb(120, 170, 255)),
                            );
                        } else {
                            let conflict = loaded
                                .conflicts_by_mod
                                .get(&m.name.to_lowercase())
                                .copied()
                                .unwrap_or_default();
                            let selected = selected_mod
                                .as_deref()
                                .is_some_and(|name| name.eq_ignore_ascii_case(&m.name));
                            let overwrites_color = egui::Color32::from_rgb(105, 220, 135);
                            let overwritten_color = egui::Color32::from_rgb(245, 105, 105);
                            let color = if conflict.0 > 0 && conflict.1 == 0 {
                                overwrites_color
                            } else if conflict.1 > 0 && conflict.0 == 0 {
                                overwritten_color
                            } else {
                                egui::Color32::WHITE
                            };
                            if ui
                                .selectable_label(
                                    selected,
                                    egui::RichText::new(m.name.as_str()).color(color),
                                )
                                .clicked()
                            {
                                *selected_mod = if selected { None } else { Some(m.name.clone()) };
                            }
                            if conflict.0 > 0 {
                                ui.colored_label(
                                    overwrites_color,
                                    format!("↑ перезаписывает {}", conflict.0),
                                );
                            }
                            if conflict.1 > 0 {
                                ui.colored_label(
                                    overwritten_color,
                                    format!("↓ перезаписан {}", conflict.1),
                                );
                            }
                        }
                    });
                }
            });
    }

    fn draw_executables(&mut self, ui: &mut egui::Ui) {
        ui.heading("Запускаемые программы через виртуальную Data");
        ui.horizontal(|ui| {
            ui.label("Название");
            ui.text_edit_singleline(&mut self.executable_name);
            ui.label("EXE");
            ui.text_edit_singleline(&mut self.executable_path);
        });
        ui.horizontal(|ui| {
            ui.label("Аргументы");
            ui.text_edit_singleline(&mut self.executable_args);
            ui.label("Рабочая папка");
            ui.text_edit_singleline(&mut self.executable_cwd);
        });
        ui.horizontal(|ui| {
            if ui.button("Добавить программу").clicked()
                && !self.executable_name.trim().is_empty()
                && !self.executable_path.trim().is_empty()
            {
                let exe = PathBuf::from(self.executable_path.trim());
                let cwd = if self.executable_cwd.trim().is_empty() {
                    exe.parent()
                        .unwrap_or_else(|| std::path::Path::new("."))
                        .to_path_buf()
                } else {
                    PathBuf::from(self.executable_cwd.trim())
                };
                self.executables.push(Executable {
                    name: self.executable_name.trim().to_string(),
                    path: exe.display().to_string(),
                    args: self.executable_args.clone(),
                    cwd: cwd.display().to_string(),
                });
                self.executable_name.clear();
                self.executable_path.clear();
                self.executable_args.clear();
                self.executable_cwd.clear();
                self.save_executables();
            }
            if let Some(rx) = &self.executable_rx {
                if let Ok(result) = rx.try_recv() {
                    self.status = match result {
                        Ok(message) => message,
                        Err(error) => format!("Ошибка запуска: {error}"),
                    };
                    self.executable_rx = None;
                }
            }
        });
        ui.separator();
        let mut remove = None;
        let mut launch = None;
        for index in 0..self.executables.len() {
            let name = self.executables[index].name.clone();
            ui.horizontal(|ui| {
                ui.label(name);
                if ui.button("Запустить").clicked() {
                    launch = Some(index);
                }
                if ui.button("Удалить").clicked() {
                    remove = Some(index);
                }
            });
        }
        if let Some(index) = launch {
            self.start_executable(index);
        }
        if let Some(index) = remove {
            self.executables.remove(index);
            self.save_executables();
        }
    }

    fn executable_config_path(&self) -> Option<PathBuf> {
        self.loaded
            .as_ref()
            .map(|loaded| loaded.instance_root.join("mo2-rust-executables.json"))
    }

    fn save_executables(&self) {
        let Some(path) = self.executable_config_path() else {
            return;
        };
        if let Ok(bytes) = serde_json::to_vec_pretty(&self.executables) {
            let temp = path.with_extension("json.tmp");
            if std::fs::write(&temp, bytes).is_ok() {
                let _ = std::fs::rename(temp, path);
            }
        }
    }

    fn load_executables(&mut self) {
        let Some(path) = self.executable_config_path() else {
            return;
        };
        self.executables = std::fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
    }

    fn start_executable(&mut self, index: usize) {
        let Some(loaded) = &self.loaded else { return };
        let Some(executable) = self.executables.get(index).cloned() else {
            return;
        };
        let root = loaded.instance_root.clone();
        let profile = loaded.profile.clone();
        let dll = root.join("usvfs_x64.dll");
        let (tx, rx) = mpsc::channel();
        self.executable_rx = Some(rx);
        self.status = format!("Запуск {} через VFS…", executable.name);
        thread::spawn(move || {
            let result = mo2_vfs::build_profile_mappings(&root, &profile)
                .and_then(|mappings| {
                    mo2_vfs::launch(
                        &dll,
                        &format!("mo2-rust-{}", profile),
                        &mappings,
                        &PathBuf::from(executable.path),
                        &executable.args,
                        &PathBuf::from(executable.cwd),
                    )
                })
                .map(|code| format!("{} завершился с кодом {code}", executable.name))
                .map_err(|error| format!("{error:#}"));
            let _ = tx.send(result);
        });
    }

    fn draw_plugins(ui: &mut egui::Ui, loaded: &mut Loaded, filter: &str) {
        let filtered: Vec<usize> = loaded
            .plugins
            .iter()
            .enumerate()
            .filter(|(_, p)| filter.is_empty() || p.name.to_lowercase().contains(filter))
            .map(|(index, _)| index)
            .collect();

        ui.label(format!(
            "Показано {} из {}   (* активен, ~ официальный/неявный)",
            filtered.len(),
            loaded.plugins.len()
        ));
        ui.separator();

        let row_height = ui.text_style_height(&egui::TextStyle::Body) + 6.0;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show_rows(ui, row_height, filtered.len(), |ui, range| {
                for index in range {
                    let p = &mut loaded.plugins[filtered[index]];
                    ui.horizontal(|ui| {
                        ui.add_sized(
                            [48.0, row_height],
                            egui::Label::new(
                                egui::RichText::new(format!("{:>5}", p.index)).monospace(),
                            ),
                        );
                        if p.implicit {
                            ui.add_sized([18.0, row_height], egui::Label::new("~"));
                            ui.label(egui::RichText::new(p.name.as_str()).weak());
                        } else {
                            ui.checkbox(&mut p.active, "");
                            ui.label(p.name.as_str());
                        }
                    });
                }
            });
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_conflicts();
        if self.building_conflicts {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.draw_top(ui);
        self.draw_bottom(ui);

        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(error) = &self.error {
                ui.colored_label(egui::Color32::LIGHT_RED, error);
                ui.separator();
            }

            let (mods_count, plugins_count) = self
                .loaded
                .as_ref()
                .map(|l| (l.mods.len(), l.plugins.len()))
                .unwrap_or((0, 0));

            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.tab, Tab::Mods, format!("Моды ({mods_count})"));
                ui.selectable_value(
                    &mut self.tab,
                    Tab::Plugins,
                    format!("Плагины ({plugins_count})"),
                );
                ui.selectable_value(&mut self.tab, Tab::Conflicts, "Конфликты".to_string());
                ui.selectable_value(&mut self.tab, Tab::Executables, "Запуск".to_string());
                ui.separator();
                ui.label("Фильтр:");
                ui.add(
                    egui::TextEdit::singleline(&mut self.filter)
                        .desired_width(280.0)
                        .hint_text("часть имени"),
                );
                if ui.button("×").clicked() {
                    self.filter.clear();
                }
            });

            if self.tab == Tab::Conflicts {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.conflict_filter,
                        ConflictFilter::All,
                        "Все пересечения",
                    );
                    ui.selectable_value(
                        &mut self.conflict_filter,
                        ConflictFilter::ModsOnly,
                        "Только между модами",
                    );
                    let options_changed = ui
                        .checkbox(&mut self.include_data, "Включать игровую Data")
                        .changed();
                    if options_changed && self.conflicts.is_some() {
                        ui.colored_label(
                            egui::Color32::YELLOW,
                            "Настройки изменены — пересчитайте конфликты",
                        );
                    }
                    let build_label = if self.building_conflicts {
                        "Строится…"
                    } else {
                        "Построить / пересчитать"
                    };
                    if ui
                        .add_enabled(!self.building_conflicts, egui::Button::new(build_label))
                        .clicked()
                    {
                        self.build_conflicts(ui.ctx());
                    }
                });

                if let Some(progress) = &self.progress {
                    ui.label(format!(
                        "Источник {}/{}: {} · {} файлов · {} каталогов",
                        progress.done,
                        progress.total,
                        progress.current,
                        progress.files,
                        progress.dirs
                    ));
                }
                if self.conflicts.is_none() && !self.building_conflicts {
                    ui.label(
                        "Сканирование запускается только по кнопке; анализ может занять время.",
                    );
                }
                ui.separator();
            }
            ui.separator();

            let filter = self.filter.to_lowercase();
            if let Some(loaded) = &mut self.loaded {
                match self.tab {
                    Tab::Mods => Self::draw_mods(ui, loaded, &filter, &mut self.selected_mod),
                    Tab::Plugins => Self::draw_plugins(ui, loaded, &filter),
                    Tab::Conflicts => {
                        if let Some(data) = &self.conflicts {
                            Self::draw_conflicts(
                                ui,
                                data,
                                &filter,
                                self.conflict_filter,
                                self.selected_mod.as_deref(),
                            );
                        }
                    }
                    Tab::Executables => self.draw_executables(ui),
                }
            } else if self.error.is_none() {
                ui.label("Укажи путь к инстансу и нажми «Загрузить».");
            }
        });
    }
}
