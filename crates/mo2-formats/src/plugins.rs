use std::fmt;

use crate::line_ending::LineEnding;
use crate::strip_bom;

/// One line of `plugins.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginEntry {
    pub name: String,
    /// `true` when the line starts with `*`.
    pub active: bool,
}

/// Contents of a profile's `plugins.txt`.
///
/// For Creation Engine games this file lists plugins in load order and uses a
/// leading `*` for active plugins. Official masters (`Skyrim.esm`, `Update.esm`,
/// DLC and Creation Club content) are deliberately **not** written here; the
/// game loads them implicitly. See `CreationGamePlugins::writePluginList()`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PluginList {
    pub header: Vec<String>,
    pub entries: Vec<PluginEntry>,
    pub line_ending: LineEnding,
}

impl PluginList {
    pub fn parse(input: &str) -> Self {
        let input = strip_bom(input);
        let mut list = Self {
            line_ending: LineEnding::detect(input),
            ..Self::default()
        };

        for raw in input.lines() {
            let line = raw.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            if line.starts_with('#') {
                list.header.push(line.to_string());
                continue;
            }

            let (active, name) = match line.strip_prefix('*') {
                Some(rest) => (true, rest),
                None => (false, line),
            };
            let name = name.trim();
            if name.is_empty() {
                continue;
            }

            list.entries.push(PluginEntry {
                name: name.to_string(),
                active,
            });
        }

        list
    }

    pub fn render(&self) -> String {
        let le = self.line_ending.as_str();
        let mut out = String::new();
        for line in &self.header {
            out.push_str(line);
            out.push_str(le);
        }
        for entry in &self.entries {
            if entry.active {
                out.push('*');
            }
            out.push_str(&entry.name);
            out.push_str(le);
        }
        out
    }

    pub fn active_count(&self) -> usize {
        self.entries.iter().filter(|e| e.active).count()
    }

    pub fn active_names(&self) -> impl Iterator<Item = &str> {
        self.entries
            .iter()
            .filter(|e| e.active)
            .map(|e| e.name.as_str())
    }

    pub fn set_active(&mut self, name: &str, active: bool) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        entry.active = active;
        true
    }
}

impl fmt::Display for PluginList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_active_and_inactive() {
        let list = PluginList::parse("# header\n*Alpha.esp\nBeta.esp\n");
        assert_eq!(list.header, vec!["# header"]);
        assert_eq!(list.entries.len(), 2);
        assert!(list.entries[0].active);
        assert_eq!(list.entries[0].name, "Alpha.esp");
        assert!(!list.entries[1].active);
        assert_eq!(list.active_count(), 1);
    }

    #[test]
    fn round_trip() {
        let input = "# header\n*Alpha.esp\nBeta.esp\n";
        assert_eq!(PluginList::parse(input).to_string(), input);
    }
}
