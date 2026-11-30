use std::collections::HashSet;
use std::path::PathBuf;

use mo2_formats::{Archives, LoadOrder, LockedOrder, ModList, ModState, PluginList};
use serde::Serialize;

use crate::error::CoreError;
use crate::read_text;

/// Paths to the files of one profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfilePaths {
    pub name: String,
    pub dir: PathBuf,
}

impl ProfilePaths {
    pub(crate) fn new(name: String, dir: PathBuf) -> Self {
        Self { name, dir }
    }

    pub fn modlist_path(&self) -> PathBuf {
        self.dir.join("modlist.txt")
    }

    pub fn plugins_path(&self) -> PathBuf {
        self.dir.join("plugins.txt")
    }

    pub fn loadorder_path(&self) -> PathBuf {
        self.dir.join("loadorder.txt")
    }

    pub fn lockedorder_path(&self) -> PathBuf {
        self.dir.join("lockedorder.txt")
    }

    pub fn archives_path(&self) -> PathBuf {
        self.dir.join("archives.txt")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.dir.join("settings.ini")
    }
}

/// One mod with its resolved numeric priority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ResolvedMod {
    /// Position in `modlist.txt` (0 = first line).
    pub file_index: usize,
    /// MO2 priority: higher wins; the first line of the file is highest.
    pub priority: i32,
    /// `enabled`, `disabled` or `foreign`.
    pub state: String,
    pub name: String,
    pub separator: bool,
}

impl ResolvedMod {
    pub fn enabled(&self) -> bool {
        self.state == "enabled"
    }
}

/// One plugin in resolved load order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PluginOrderEntry {
    pub index: usize,
    pub name: String,
    pub active: bool,
    /// `true` when the plugin is absent from `plugins.txt` but present in
    /// `loadorder.txt`. For Creation Engine games these are official masters
    /// (base game, DLC, Creation Club), which the game loads implicitly.
    pub implicit: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileStats {
    pub mods_total: usize,
    pub mods_enabled: usize,
    pub mods_disabled: usize,
    pub mods_foreign: usize,
    pub mods_separators: usize,
    pub plugins_total: usize,
    pub plugins_active: usize,
    pub plugins_inactive: usize,
    pub load_order_total: usize,
    pub archives_total: usize,
    pub locked_plugins: usize,
}

/// Everything read from one profile.
#[derive(Debug, Clone)]
pub struct ProfileSnapshot {
    pub paths: ProfilePaths,
    pub mods: ModList,
    pub plugins: PluginList,
    pub load_order: LoadOrder,
    pub archives: Archives,
    pub locked: LockedOrder,
}

impl ProfileSnapshot {
    pub fn load(paths: ProfilePaths) -> Result<Self, CoreError> {
        let modlist_path = paths.modlist_path();
        let mods_text = read_text(&modlist_path)?;
        let mods = ModList::parse(&mods_text).map_err(|source| CoreError::Parse {
            path: modlist_path,
            source,
        })?;

        let plugins = PluginList::parse(&read_text(&paths.plugins_path())?);
        let load_order = LoadOrder::parse(&read_text(&paths.loadorder_path())?);
        let archives = Archives::parse(&read_text(&paths.archives_path())?);
        let locked = LockedOrder::parse(&read_text(&paths.lockedorder_path())?);

        Ok(Self {
            paths,
            mods,
            plugins,
            load_order,
            archives,
            locked,
        })
    }

    pub fn stats(&self) -> ProfileStats {
        let mods_total = self.mods.entries.len();
        let mods_enabled = self.mods.count(ModState::Enabled);
        let mods_disabled = self.mods.count(ModState::Disabled);
        let mods_foreign = self.mods.count(ModState::Foreign);
        let mods_separators = self
            .mods
            .entries
            .iter()
            .filter(|e| is_separator(&e.name))
            .count();

        let plugins_total = self.plugins.entries.len();
        let plugins_active = self.plugins.active_count();

        ProfileStats {
            mods_total,
            mods_enabled,
            mods_disabled,
            mods_foreign,
            mods_separators,
            plugins_total,
            plugins_active,
            plugins_inactive: plugins_total - plugins_active,
            load_order_total: self.load_order.plugins.len(),
            archives_total: self.archives.entries.len(),
            locked_plugins: self.locked.entries.len(),
        }
    }

    /// Mods with priorities as MO2 computes them from `modlist.txt` order.
    pub fn resolved_mods(&self) -> Vec<ResolvedMod> {
        let n = self.mods.entries.len() as i32;
        self.mods
            .entries
            .iter()
            .enumerate()
            .map(|(index, entry)| ResolvedMod {
                file_index: index,
                priority: n - 1 - index as i32,
                state: entry.state.as_str().to_string(),
                name: entry.name.clone(),
                separator: is_separator(&entry.name),
            })
            .collect()
    }

    /// Full load order with active flags.
    ///
    /// Starts from `loadorder.txt` (which includes official masters) and appends
    /// any plugin present in `plugins.txt` but missing from the load order.
    /// Matching is case-insensitive, as on Windows.
    ///
    /// A plugin in `loadorder.txt` but absent from `plugins.txt` is treated as
    /// implicitly active: MO2 deliberately omits official masters from
    /// `plugins.txt`, and the game always loads them.
    pub fn load_order_with_state(&self) -> Vec<PluginOrderEntry> {
        let known: HashSet<String> = self
            .plugins
            .entries
            .iter()
            .map(|e| e.name.to_ascii_lowercase())
            .collect();
        let active: HashSet<String> = self
            .plugins
            .entries
            .iter()
            .filter(|e| e.active)
            .map(|e| e.name.to_ascii_lowercase())
            .collect();

        let mut seen: HashSet<String> = HashSet::new();
        let mut result = Vec::new();

        for name in &self.load_order.plugins {
            let key = name.to_ascii_lowercase();
            if !seen.insert(key.clone()) {
                continue;
            }

            let (is_active, implicit) = if known.contains(&key) {
                (active.contains(&key), false)
            } else {
                (true, true)
            };

            result.push(PluginOrderEntry {
                index: result.len(),
                name: name.clone(),
                active: is_active,
                implicit,
            });
        }

        for entry in &self.plugins.entries {
            let key = entry.name.to_ascii_lowercase();
            if !seen.insert(key) {
                continue;
            }
            result.push(PluginOrderEntry {
                index: result.len(),
                name: entry.name.clone(),
                active: entry.active,
                implicit: false,
            });
        }

        result
    }
}

/// MO2 identifies separators by the `_separator` suffix
/// (`ModInfo::isSeparatorName`).
fn is_separator(name: &str) -> bool {
    name.ends_with("_separator")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(modlist: &str, plugins: &str, loadorder: &str) -> ProfileSnapshot {
        ProfileSnapshot {
            paths: ProfilePaths::new("test".into(), PathBuf::from(".")),
            mods: ModList::parse(modlist).unwrap(),
            plugins: PluginList::parse(plugins),
            load_order: LoadOrder::parse(loadorder),
            archives: Archives::default(),
            locked: LockedOrder::default(),
        }
    }

    #[test]
    fn priorities_are_inverted() {
        let snap = snapshot("+A\n+B\n+C\n", "", "");
        let mods = snap.resolved_mods();
        assert_eq!(mods[0].priority, 2);
        assert_eq!(mods[1].priority, 1);
        assert_eq!(mods[2].priority, 0);
    }

    #[test]
    fn stats_are_dynamic() {
        let snap = snapshot(
            "+A\n-B\n*DLC: Dawnguard\n-__separator\n",
            "*One.esp\nTwo.esp\n",
            "Skyrim.esm\nOne.esp\n",
        );
        let stats = snap.stats();
        assert_eq!(stats.mods_total, 4);
        assert_eq!(stats.mods_enabled, 1);
        assert_eq!(stats.mods_disabled, 2);
        assert_eq!(stats.mods_foreign, 1);
        assert_eq!(stats.mods_separators, 1);
        assert_eq!(stats.plugins_total, 2);
        assert_eq!(stats.plugins_active, 1);
        assert_eq!(stats.load_order_total, 2);
    }

    #[test]
    fn load_order_marks_active_case_insensitively() {
        let snap = snapshot("", "*one.ESP\nTwo.esp\n", "One.esp\nTwo.esp\n");
        let order = snap.load_order_with_state();
        assert_eq!(order.len(), 2);
        assert!(order[0].active);
        assert!(!order[0].implicit);
        assert!(!order[1].active);
        assert!(!order[1].implicit);
    }

    #[test]
    fn plugins_absent_from_plugins_txt_are_implicitly_active() {
        let snap = snapshot("", "*One.esp\n", "Skyrim.esm\nOne.esp\n");
        let order = snap.load_order_with_state();
        assert!(order[0].active);
        assert!(order[0].implicit);
        assert!(order[1].active);
        assert!(!order[1].implicit);
    }

    #[test]
    fn real_instance_invariants() {
        let root = std::path::Path::new(r"E:\MO2");
        if !root.is_dir() {
            return;
        }

        let instance = crate::Instance::open(root).unwrap();
        let profile = instance.default_profile().unwrap();
        let snap = ProfileSnapshot::load(instance.profile(&profile).unwrap()).unwrap();

        let stats = snap.stats();
        assert_eq!(
            stats.mods_enabled + stats.mods_disabled + stats.mods_foreign,
            stats.mods_total
        );

        let mods = snap.resolved_mods();
        if mods.is_empty() {
            return;
        }
        let n = mods.len() as i32;
        let mut priorities: Vec<i32> = mods.iter().map(|m| m.priority).collect();
        priorities.sort_unstable();
        assert_eq!(priorities.first(), Some(&0));
        assert_eq!(priorities.last(), Some(&(n - 1)));
        priorities.dedup();
        assert_eq!(priorities.len(), mods.len(), "priorities must be unique");
    }
}
