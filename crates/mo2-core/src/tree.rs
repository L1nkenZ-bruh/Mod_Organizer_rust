//! Merged virtual `Data` tree and conflict analysis.
//!
//! This is the Phase 1.4 core: it walks every enabled mod, the game's `Data`
//! directory and the `overwrite` directory, and merges them into one tree.
//! Files are matched case-insensitively, as on Windows. The highest-priority
//! origin becomes the winner; the rest are alternatives.
//!
//! The representation is deliberately compact:
//!
//! - directories store their name once and reference children by `u32` id;
//! - a file stores only its own name, not the full path;
//! - a file with a single origin stores one `u32`; alternatives are boxed only
//!   when a real conflict exists.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::Serialize;

use crate::error::CoreError;
use crate::profile::ProfileSnapshot;
use crate::Instance;

pub type OriginId = u32;
pub type NodeId = u32;
pub type FileId = u32;

/// What kind of source a file comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum OriginKind {
    /// The game's own `Data` directory.
    Data,
    /// A regular mod directory.
    Mod,
    /// The instance's `overwrite` directory.
    Overwrite,
}

#[derive(Debug, Clone, Serialize)]
pub struct Origin {
    pub name: String,
    pub priority: i32,
    pub kind: OriginKind,
    /// Number of visible files this origin contributes to the merged tree.
    /// A file that is later overwritten still counts for the losing origin.
    pub files: usize,
}

/// One directory in the merged tree. The root is node `0` and has an empty name.
#[derive(Debug, Clone)]
pub struct DirNode {
    pub name: String,
    pub parent: NodeId,
    pub dirs: Vec<NodeId>,
    pub files: Vec<FileId>,
}

/// Origins of one file, winner first.
///
/// Origins are inserted in ascending priority order, so a new origin always
/// becomes the winner and is pushed to the front.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origins {
    One(OriginId),
    Many(Box<Vec<OriginId>>),
}

impl Origins {
    pub fn len(&self) -> usize {
        match self {
            Self::One(_) => 1,
            Self::Many(ids) => ids.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        false
    }

    pub fn winner(&self) -> OriginId {
        match self {
            Self::One(id) => *id,
            Self::Many(ids) => ids[0],
        }
    }

    pub fn as_slice(&self) -> &[OriginId] {
        match self {
            Self::One(id) => std::slice::from_ref(id),
            Self::Many(ids) => ids,
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = OriginId> + '_ {
        self.as_slice().iter().copied()
    }

    fn add(&mut self, origin: OriginId) {
        match self {
            Self::One(first) => {
                if *first == origin {
                    return;
                }
                *self = Self::Many(Box::new(vec![origin, *first]));
            }
            Self::Many(ids) => {
                if ids.contains(&origin) {
                    return;
                }
                ids.insert(0, origin);
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct FileNode {
    pub name: String,
    pub parent: NodeId,
    origins: Origins,
}

impl FileNode {
    pub fn origins(&self) -> &Origins {
        &self.origins
    }

    pub fn winner(&self) -> OriginId {
        self.origins.winner()
    }
}

#[derive(Debug, Clone)]
pub struct FileTree {
    pub origins: Vec<Origin>,
    pub nodes: Vec<DirNode>,
    pub files: Vec<FileNode>,
    pub walk_errors: usize,
    summary_mods: HashMap<String, ModConflictSummary>,
}

/// One origin to merge into the tree.
#[derive(Debug, Clone)]
pub struct OriginSpec {
    pub name: String,
    pub path: PathBuf,
    pub priority: i32,
    pub kind: OriginKind,
}

#[derive(Debug, Clone, Default)]
pub struct TreeOptions {
    /// Include the game's `Data` directory as origin 0.
    pub include_data: bool,
    /// Override the game `Data` directory (otherwise read from `ModOrganizer.ini`).
    pub data_dir: Option<PathBuf>,
    /// Treat mod directories that are absent from `modlist.txt` as enabled, at
    /// the top of the list, the way MO2 does on refresh.
    pub include_new_mods: bool,
}

impl TreeOptions {
    pub fn with_data() -> Self {
        Self {
            include_data: true,
            data_dir: None,
            include_new_mods: true,
        }
    }

    pub fn without_data() -> Self {
        Self {
            include_data: false,
            data_dir: None,
            include_new_mods: true,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TreeProgress {
    pub done: usize,
    pub total: usize,
    pub dirs: usize,
    pub files: usize,
    pub current: String,
}

/// Build the list of origins for a profile, in ascending priority order.
///
/// Order follows MO2's `Profile::refreshModStatus()` and
/// `DirectoryRefresher::refresh()`:
///
/// - `data` first, priority `0`;
/// - enabled regular mods, `priority + 1`;
/// - mod directories absent from `modlist.txt` above all regular mods;
/// - `overwrite` last.
///
/// Disabled mods, separators, backups and foreign pseudo-mods are skipped.
/// Foreign pseudo-mods represent DLC/Creation Club content that is already part
/// of `Data`, so adding them again would only duplicate origins.
pub fn plan_origins(
    instance: &Instance,
    snapshot: &ProfileSnapshot,
    options: &TreeOptions,
) -> Result<Vec<OriginSpec>, CoreError> {
    let mods_dir = instance.mods_dir();
    let on_disk = instance.mods_on_disk()?;
    let disk: HashMap<String, String> = on_disk
        .iter()
        .map(|name| (name.to_lowercase(), name.clone()))
        .collect();

    let mut specs = Vec::new();

    if options.include_data {
        let data = match &options.data_dir {
            Some(path) => Some(path.clone()),
            None => instance.game_data_dir()?,
        };
        if let Some(path) = data {
            if path.is_dir() {
                specs.push(OriginSpec {
                    name: "data".to_string(),
                    path,
                    priority: 0,
                    kind: OriginKind::Data,
                });
            }
        }
    }

    let mut seen: HashSet<String> = HashSet::new();

    for entry in snapshot.resolved_mods() {
        let key = entry.name.to_lowercase();
        let on_disk_name = disk.get(&key);

        // Mark every mod that exists on disk as seen, even if it is disabled:
        // it must not be treated as a newly installed mod below.
        if on_disk_name.is_some() {
            seen.insert(key.clone());
        }

        let special = key == "overwrite" || is_separator(&entry.name) || is_backup(&entry.name);
        if special || !entry.enabled() || entry.state == "foreign" {
            continue;
        }

        let Some(actual) = on_disk_name else {
            continue;
        };

        let mod_root = mods_dir.join(actual);
        let source = if mod_root.join("Data").is_dir() {
            mod_root.join("Data")
        } else {
            mod_root
        };
        specs.push(OriginSpec {
            name: actual.clone(),
            path: source,
            priority: entry.priority + 1,
            kind: OriginKind::Mod,
        });
    }

    if options.include_new_mods {
        let mut next = specs.iter().map(|spec| spec.priority).max().unwrap_or(0) + 1;

        for name in &on_disk {
            let key = name.to_lowercase();
            if seen.contains(&key) || key == "overwrite" || is_separator(name) || is_backup(name) {
                continue;
            }

            let mod_root = mods_dir.join(name);
            if !mod_root.is_dir() {
                continue;
            }
            let path = if mod_root.join("Data").is_dir() {
                mod_root.join("Data")
            } else {
                mod_root
            };

            specs.push(OriginSpec {
                name: name.clone(),
                path,
                priority: next,
                kind: OriginKind::Mod,
            });
            next += 1;
        }
    }

    let overwrite_root = instance.overwrite_dir();
    if overwrite_root.is_dir() {
        let overwrite = if overwrite_root.join("Data").is_dir() {
            overwrite_root.join("Data")
        } else {
            overwrite_root
        };
        let priority = specs.iter().map(|spec| spec.priority).max().unwrap_or(0) + 1;
        specs.push(OriginSpec {
            name: "overwrite".to_string(),
            path: overwrite,
            priority,
            kind: OriginKind::Overwrite,
        });
    }

    specs.sort_by_key(|spec| spec.priority);
    Ok(specs)
}

impl FileTree {
    /// Merge all origins into one tree.
    ///
    /// `on_progress` is called after every origin. Returning `false` cancels the
    /// build and yields `Ok(None)`.
    pub fn build(
        origins: &[OriginSpec],
        mut on_progress: impl FnMut(&TreeProgress) -> bool,
    ) -> Result<Option<Self>, CoreError> {
        let mut specs: Vec<&OriginSpec> = origins.iter().collect();
        specs.sort_by_key(|spec| (spec.priority, spec.name.to_lowercase()));

        let mut builder = Builder {
            origins: specs
                .iter()
                .map(|spec| Origin {
                    name: spec.name.clone(),
                    priority: spec.priority,
                    kind: spec.kind,
                    files: 0,
                })
                .collect(),
            nodes: vec![BuildNode::root()],
            files: Vec::new(),
            walk_errors: 0,
        };

        let total = specs.len();
        for (index, spec) in specs.iter().enumerate() {
            if !spec.path.is_dir() {
                builder.walk_errors += 1;
            } else {
                builder.walk_dir(&spec.path, 0, index as OriginId, true);
            }

            let progress = TreeProgress {
                done: index + 1,
                total,
                dirs: builder.nodes.len(),
                files: builder.files.len(),
                current: spec.name.clone(),
            };
            if !on_progress(&progress) {
                return Ok(None);
            }
        }

        let nodes = builder.nodes.into_iter().map(|node| node.dir).collect();
        let mut tree = Self {
            origins: builder.origins,
            nodes,
            files: builder.files,
            walk_errors: builder.walk_errors,
            summary_mods: HashMap::new(),
        };
        let summary = tree.summary();
        tree.summary_mods = summary
            .mods
            .into_iter()
            .map(|entry| (entry.name.to_lowercase(), entry))
            .collect();

        Ok(Some(tree))
    }

    pub fn root(&self) -> NodeId {
        0
    }

    pub fn origin_by_name(&self, name: &str) -> Option<OriginId> {
        self.origins
            .iter()
            .position(|origin| origin.name.eq_ignore_ascii_case(name))
            .map(|index| index as OriginId)
    }

    pub fn mod_conflict_summary(&self, name: &str) -> Option<&ModConflictSummary> {
        self.summary_mods.get(&name.to_lowercase())
    }

    /// Full display path of a file, using backslashes.
    pub fn file_path(&self, file: FileId) -> String {
        let node = &self.files[file as usize];
        let mut parts: Vec<&str> = Vec::new();
        let mut parent = node.parent;

        while parent != 0 {
            let dir = &self.nodes[parent as usize];
            parts.push(&dir.name);
            parent = dir.parent;
        }

        parts.reverse();
        let mut path = parts.join("\\");
        if !path.is_empty() {
            path.push('\\');
        }
        path.push_str(&node.name);
        path
    }

    /// Per-origin conflict counters, plus totals for the whole tree.
    pub fn summary(&self) -> TreeSummary {
        let count = self.origins.len();
        let mut wins = vec![0usize; count];
        let mut overwrites = vec![0usize; count];
        let mut overwritten = vec![0usize; count];

        let mut conflicting_files = 0usize;
        let mut mod_conflicting_files = 0usize;

        for file in &self.files {
            let ids = file.origins.as_slice();
            if ids.len() >= 2 {
                conflicting_files += 1;
            }

            let mut first_mod: Option<OriginId> = None;
            let mut mod_count = 0usize;

            for &id in ids {
                if self.origins[id as usize].kind == OriginKind::Data {
                    continue;
                }
                if first_mod.is_none() {
                    first_mod = Some(id);
                } else {
                    overwritten[id as usize] += 1;
                }
                mod_count += 1;
            }

            if let Some(winner) = first_mod {
                wins[winner as usize] += 1;
                if mod_count >= 2 {
                    mod_conflicting_files += 1;
                    overwrites[winner as usize] += 1;
                }
            }
        }

        let mut mods = Vec::new();
        let mut redundant_mods = 0usize;

        for (index, origin) in self.origins.iter().enumerate() {
            if origin.kind == OriginKind::Data {
                continue;
            }

            let state = if origin.files > 0 && wins[index] == 0 {
                redundant_mods += 1;
                ConflictState::Redundant
            } else if overwrites[index] > 0 && overwritten[index] > 0 {
                ConflictState::Mixed
            } else if overwrites[index] > 0 {
                ConflictState::Overwrite
            } else if overwritten[index] > 0 {
                ConflictState::Overwritten
            } else {
                ConflictState::None
            };

            mods.push(ModConflictSummary {
                name: origin.name.clone(),
                priority: origin.priority,
                kind: origin.kind,
                files: origin.files,
                wins: wins[index],
                overwrites: overwrites[index],
                overwritten: overwritten[index],
                state,
            });
        }

        mods.sort_by_key(|entry| entry.priority);

        TreeSummary {
            origins: self.origins.len(),
            dirs: self.nodes.len().saturating_sub(1),
            files: self.files.len(),
            walk_errors: self.walk_errors,
            conflicting_files,
            mod_conflicting_files,
            redundant_mods,
            mods,
        }
    }

    /// All files with at least two origins.
    ///
    /// With `include_data == false`, a file that is only shadowing vanilla
    /// `Data` is not a conflict: MO2 does not flag those either.
    pub fn conflicts(&self, include_data: bool) -> Vec<ConflictRow> {
        self.collect_conflicts(include_data, None)
    }

    /// Conflicts where `origin` is the winner or one of the alternatives.
    pub fn conflicts_for(&self, origin: OriginId, include_data: bool) -> Vec<ConflictRow> {
        self.collect_conflicts(include_data, Some(origin))
    }

    fn collect_conflicts(&self, include_data: bool, only: Option<OriginId>) -> Vec<ConflictRow> {
        let mut rows = Vec::new();

        for (index, file) in self.files.iter().enumerate() {
            let ids = file.origins.as_slice();
            if ids.len() < 2 {
                continue;
            }

            let mod_count = ids
                .iter()
                .filter(|id| self.origins[**id as usize].kind != OriginKind::Data)
                .count();

            if !include_data && mod_count < 2 {
                continue;
            }
            if let Some(origin) = only {
                if !ids.contains(&origin) {
                    continue;
                }
            }

            rows.push(ConflictRow {
                path: self.file_path(index as FileId),
                origins: ids.to_vec(),
                mod_count,
            });
        }

        rows.sort_by(|left, right| left.path.cmp(&right.path));
        rows
    }

    /// Human-readable origins of one conflict row, winner first.
    pub fn describe(&self, row: &ConflictRow) -> Vec<ConflictOrigin> {
        row.origins
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let origin = &self.origins[*id as usize];
                ConflictOrigin {
                    name: origin.name.clone(),
                    priority: origin.priority,
                    kind: origin.kind,
                    winner: index == 0,
                }
            })
            .collect()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct TreeSummary {
    pub origins: usize,
    pub dirs: usize,
    pub files: usize,
    pub walk_errors: usize,
    /// Files with at least two origins, including `data`.
    pub conflicting_files: usize,
    /// Files with at least two non-`data` origins.
    pub mod_conflicting_files: usize,
    pub redundant_mods: usize,
    pub mods: Vec<ModConflictSummary>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ModConflictSummary {
    pub name: String,
    pub priority: i32,
    pub kind: OriginKind,
    pub files: usize,
    pub wins: usize,
    pub overwrites: usize,
    pub overwritten: usize,
    pub state: ConflictState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ConflictState {
    None,
    Overwrite,
    Overwritten,
    Mixed,
    /// The mod contributes files, but every one of them is hidden by a
    /// higher-priority mod.
    Redundant,
}

#[derive(Debug, Clone)]
pub struct ConflictRow {
    pub path: String,
    /// Winner first, `data` (when present) last.
    pub origins: Vec<OriginId>,
    /// Number of non-`data` origins.
    pub mod_count: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ConflictOrigin {
    pub name: String,
    pub priority: i32,
    pub kind: OriginKind,
    pub winner: bool,
}

struct BuildNode {
    dir: DirNode,
    dirs: HashMap<Box<str>, NodeId>,
    files: HashMap<Box<str>, FileId>,
}

impl BuildNode {
    fn root() -> Self {
        Self {
            dir: DirNode {
                name: String::new(),
                parent: 0,
                dirs: Vec::new(),
                files: Vec::new(),
            },
            dirs: HashMap::new(),
            files: HashMap::new(),
        }
    }
}

struct Builder {
    origins: Vec<Origin>,
    nodes: Vec<BuildNode>,
    files: Vec<FileNode>,
    walk_errors: usize,
}

impl Builder {
    fn walk_dir(&mut self, path: &std::path::Path, node: NodeId, origin: OriginId, root: bool) {
        let entries = match std::fs::read_dir(path) {
            Ok(entries) => entries,
            Err(_) => {
                self.walk_errors += 1;
                return;
            }
        };

        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    self.walk_errors += 1;
                    continue;
                }
            };

            let name = entry.file_name().to_string_lossy().into_owned();

            // MO2 removes these from the virtual Data root.
            if root
                && (name.eq_ignore_ascii_case("meta.ini")
                    || name.eq_ignore_ascii_case("readme.txt"))
            {
                continue;
            }

            // MO2's hidden files: `.mohidden` suffix on a file or directory.
            if ends_with_ignore_ascii_case(&name, ".mohidden") {
                continue;
            }

            let file_type = match entry.file_type() {
                Ok(kind) => kind,
                Err(_) => {
                    self.walk_errors += 1;
                    continue;
                }
            };

            let is_dir = if file_type.is_symlink() {
                match std::fs::metadata(entry.path()) {
                    Ok(meta) => meta.is_dir(),
                    Err(_) => {
                        self.walk_errors += 1;
                        continue;
                    }
                }
            } else {
                file_type.is_dir()
            };

            if is_dir {
                if root && name.eq_ignore_ascii_case("fomod") {
                    continue;
                }
                let child = self.ensure_dir(node, &name);
                self.walk_dir(&entry.path(), child, origin, false);
            } else {
                self.insert_file(node, &name, origin);
            }
        }
    }

    fn ensure_dir(&mut self, parent: NodeId, name: &str) -> NodeId {
        let key = lower(name);
        if let Some(&id) = self.nodes[parent as usize].dirs.get(key.as_ref()) {
            return id;
        }

        let id = self.nodes.len() as NodeId;
        self.nodes.push(BuildNode {
            dir: DirNode {
                name: name.to_string(),
                parent,
                dirs: Vec::new(),
                files: Vec::new(),
            },
            dirs: HashMap::new(),
            files: HashMap::new(),
        });
        self.nodes[parent as usize]
            .dirs
            .insert(key.into_owned().into_boxed_str(), id);
        id
    }

    fn insert_file(&mut self, parent: NodeId, name: &str, origin: OriginId) {
        let key = lower(name);

        if let Some(&id) = self.nodes[parent as usize].files.get(key.as_ref()) {
            let origins = &mut self.files[id as usize].origins;
            if !origins.as_slice().contains(&origin) {
                origins.add(origin);
                self.origins[origin as usize].files += 1;
            }
            return;
        }

        let id = self.files.len() as FileId;
        self.files.push(FileNode {
            name: name.to_string(),
            parent,
            origins: Origins::One(origin),
        });
        self.nodes[parent as usize]
            .files
            .insert(key.into_owned().into_boxed_str(), id);
        self.origins[origin as usize].files += 1;
    }
}

/// Lowercase a name for case-insensitive lookup without allocating when the
/// name is already lowercase ASCII.
fn lower(name: &str) -> Cow<'_, str> {
    if name.is_ascii() {
        if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
            Cow::Owned(name.to_ascii_lowercase())
        } else {
            Cow::Borrowed(name)
        }
    } else {
        Cow::Owned(name.to_lowercase())
    }
}

fn ends_with_ignore_ascii_case(value: &str, suffix: &str) -> bool {
    value.len() >= suffix.len()
        && value.as_bytes()[value.len() - suffix.len()..].eq_ignore_ascii_case(suffix.as_bytes())
}

/// MO2 identifies separators by the `_separator` suffix.
fn is_separator(name: &str) -> bool {
    name.ends_with("_separator")
}

/// MO2 identifies backups with the anchored regex `.*backup[0-9]*`.
fn is_backup(name: &str) -> bool {
    match name.rfind("backup") {
        Some(index) => name[index + "backup".len()..]
            .bytes()
            .all(|byte| byte.is_ascii_digit()),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};

    static NEXT_ID: AtomicUsize = AtomicUsize::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
            let path =
                std::env::temp_dir().join(format!("mo2-tree-test-{}-{}", std::process::id(), id));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn write(&self, relative: &str, contents: &str) {
            let path = self.0.join(relative);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(path, contents).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn spec(name: &str, path: &Path, priority: i32, kind: OriginKind) -> OriginSpec {
        OriginSpec {
            name: name.to_string(),
            path: path.to_path_buf(),
            priority,
            kind,
        }
    }

    fn build(specs: &[OriginSpec]) -> FileTree {
        FileTree::build(specs, |_| true)
            .unwrap()
            .expect("build must not be cancelled")
    }

    #[test]
    fn highest_priority_wins_and_names_are_case_insensitive() {
        let temp = TempDir::new();
        temp.write("low/Textures/Foo.dds", "low");
        temp.write("high/textures/foo.DDS", "high");

        let tree = build(&[
            spec("low", &temp.path().join("low"), 1, OriginKind::Mod),
            spec("high", &temp.path().join("high"), 2, OriginKind::Mod),
        ]);

        assert_eq!(tree.files.len(), 1);
        let file = &tree.files[0];
        assert_eq!(file.origins().len(), 2);
        assert_eq!(tree.origins[file.winner() as usize].name, "high");
        assert_eq!(tree.file_path(0), "Textures\\Foo.dds");
    }

    #[test]
    fn data_files_do_not_count_as_mod_conflicts() {
        let temp = TempDir::new();
        temp.write("data/meshes/foo.nif", "vanilla");
        temp.write("mod/meshes/foo.nif", "mod");

        let tree = build(&[
            spec("data", &temp.path().join("data"), 0, OriginKind::Data),
            spec("mod", &temp.path().join("mod"), 1, OriginKind::Mod),
        ]);

        let summary = tree.summary();
        assert_eq!(summary.conflicting_files, 1);
        assert_eq!(summary.mod_conflicting_files, 0);
        assert_eq!(tree.conflicts(false).len(), 0);
        assert_eq!(tree.conflicts(true).len(), 1);
        assert_eq!(summary.mods.len(), 1);
        assert_eq!(summary.mods[0].state, ConflictState::None);
    }

    #[test]
    fn mod_conflicts_are_counted_per_origin() {
        let temp = TempDir::new();
        temp.write("a/shared.dds", "a");
        temp.write("a/only-a.dds", "a");
        temp.write("b/shared.dds", "b");

        let tree = build(&[
            spec("a", &temp.path().join("a"), 1, OriginKind::Mod),
            spec("b", &temp.path().join("b"), 2, OriginKind::Mod),
        ]);

        let summary = tree.summary();
        assert_eq!(summary.mod_conflicting_files, 1);

        let a = summary.mods.iter().find(|m| m.name == "a").unwrap();
        let b = summary.mods.iter().find(|m| m.name == "b").unwrap();
        assert_eq!(a.overwrites, 0);
        assert_eq!(a.overwritten, 1);
        assert_eq!(a.state, ConflictState::Overwritten);
        assert_eq!(b.overwrites, 1);
        assert_eq!(b.overwritten, 0);
        assert_eq!(b.state, ConflictState::Overwrite);

        let rows = tree.conflicts(false);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].path, "shared.dds");
        assert_eq!(rows[0].mod_count, 2);
    }

    #[test]
    fn fully_overwritten_mod_is_redundant() {
        let temp = TempDir::new();
        temp.write("low/only.dds", "low");
        temp.write("high/only.dds", "high");

        let tree = build(&[
            spec("low", &temp.path().join("low"), 1, OriginKind::Mod),
            spec("high", &temp.path().join("high"), 2, OriginKind::Mod),
        ]);

        let summary = tree.summary();
        let low = summary.mods.iter().find(|m| m.name == "low").unwrap();
        assert_eq!(low.wins, 0);
        assert_eq!(low.state, ConflictState::Redundant);
        assert_eq!(summary.redundant_mods, 1);
    }

    #[test]
    fn overwrite_is_last_and_wins() {
        let temp = TempDir::new();
        temp.write("mod/foo.txt", "mod");
        temp.write("overwrite/foo.txt", "overwrite");

        let tree = build(&[
            spec("mod", &temp.path().join("mod"), 1, OriginKind::Mod),
            spec(
                "overwrite",
                &temp.path().join("overwrite"),
                2,
                OriginKind::Overwrite,
            ),
        ]);

        let file = &tree.files[0];
        assert_eq!(tree.origins[file.winner() as usize].name, "overwrite");
    }

    #[test]
    fn nested_data_directory_is_used_as_mod_root() {
        let temp = TempDir::new();
        let root = temp.path().join("instance");
        fs::create_dir_all(root.join("mods/Nested/Data/meshes")).unwrap();
        fs::create_dir_all(root.join("profiles/Default")).unwrap();
        fs::write(root.join("mods/Nested/Data/meshes/example.nif"), "file").unwrap();
        fs::write(root.join("profiles/Default/modlist.txt"), "+Nested\n").unwrap();
        fs::write(root.join("profiles/Default/plugins.txt"), "").unwrap();
        fs::write(root.join("profiles/Default/loadorder.txt"), "").unwrap();
        let instance = Instance::open(&root).unwrap();
        let snapshot = ProfileSnapshot::load(instance.profile("Default").unwrap()).unwrap();
        let specs = plan_origins(&instance, &snapshot, &TreeOptions::without_data()).unwrap();
        assert_eq!(specs[0].path, root.join("mods/Nested/Data"));
    }

    #[test]
    fn root_metadata_and_fomod_are_removed() {
        let temp = TempDir::new();
        temp.write("mod/meta.ini", "meta");
        temp.write("mod/readme.txt", "readme");
        temp.write("mod/fomod/info.xml", "fomod");
        temp.write("mod/meshes/keep.nif", "keep");
        temp.write("mod/nested/meta.ini", "nested meta");

        let tree = build(&[spec("mod", &temp.path().join("mod"), 1, OriginKind::Mod)]);

        assert_eq!(tree.files.len(), 2);
        let paths: Vec<String> = (0..tree.files.len() as FileId)
            .map(|id| tree.file_path(id))
            .collect();
        assert!(paths.contains(&"meshes\\keep.nif".to_string()));
        assert!(paths.contains(&"nested\\meta.ini".to_string()));
    }

    #[test]
    fn hidden_files_are_skipped() {
        let temp = TempDir::new();
        temp.write("mod/hidden.mohidden", "x");
        temp.write("mod/textures.mohidden/foo.dds", "x");
        temp.write("mod/visible.dds", "x");

        let tree = build(&[spec("mod", &temp.path().join("mod"), 1, OriginKind::Mod)]);

        assert_eq!(tree.files.len(), 1);
        assert_eq!(tree.file_path(0), "visible.dds");
    }

    #[test]
    fn missing_origin_is_a_walk_error_not_a_failure() {
        let temp = TempDir::new();
        let tree = build(&[spec(
            "missing",
            &temp.path().join("does-not-exist"),
            1,
            OriginKind::Mod,
        )]);
        assert_eq!(tree.files.len(), 0);
        assert_eq!(tree.walk_errors, 1);
    }

    #[test]
    fn progress_can_cancel_the_build() {
        let temp = TempDir::new();
        temp.write("a/foo.txt", "a");
        let result = FileTree::build(
            &[spec("a", &temp.path().join("a"), 1, OriginKind::Mod)],
            |_| false,
        )
        .unwrap();
        assert!(result.is_none());
    }

    #[test]
    fn backup_names_match_mo2_regex() {
        assert!(is_backup("mod backup"));
        assert!(is_backup("mod backup12"));
        assert!(!is_backup("backup mod"));
        assert!(!is_backup("Backup"));
        assert!(!is_backup("mod"));
    }
}
