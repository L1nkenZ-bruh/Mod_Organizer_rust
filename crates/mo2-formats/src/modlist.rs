use std::collections::HashSet;
use std::fmt;

use crate::error::ParseError;
use crate::line_ending::LineEnding;
use crate::strip_bom;

/// Enabled state encoded by the first character of a `modlist.txt` line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModState {
    /// `+` — regular mod, enabled.
    Enabled,
    /// `-` — regular mod, disabled.
    Disabled,
    /// `*` — foreign mod (DLC, Creation Club, files outside MO2).
    Foreign,
}

impl ModState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
            Self::Foreign => "foreign",
        }
    }

    pub fn is_enabled(self) -> bool {
        !matches!(self, Self::Disabled)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModListEntry {
    pub state: ModState,
    pub name: String,
}

impl ModListEntry {
    pub fn enabled(&self) -> bool {
        self.state.is_enabled()
    }

    pub fn foreign(&self) -> bool {
        self.state == ModState::Foreign
    }
}

/// Contents of a profile's `modlist.txt`.
///
/// **Order matters.** MO2 writes the list with the *highest* priority first and
/// the lowest priority last. The UI shows the opposite order (lowest at the top,
/// highest at the bottom, overwrite at the very bottom). [`ModList::priorities`]
/// converts file order into the numeric priority MO2 uses internally.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModList {
    pub header: Vec<String>,
    pub entries: Vec<ModListEntry>,
    pub line_ending: LineEnding,
}

impl ModList {
    /// Parse a `modlist.txt` document.
    ///
    /// Duplicate names are ignored: MO2 keeps the first occurrence, matching
    /// `Profile::refreshModStatus()`.
    pub fn parse(input: &str) -> Result<Self, ParseError> {
        let input = strip_bom(input);
        let mut list = Self {
            line_ending: LineEnding::detect(input),
            ..Self::default()
        };
        let mut seen: HashSet<String> = HashSet::new();

        for raw in input.lines() {
            let line = raw.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            if line.starts_with('#') {
                list.header.push(line.to_string());
                continue;
            }

            let (state, rest) = match line.as_bytes()[0] {
                b'-' => (ModState::Disabled, &line[1..]),
                b'+' => (ModState::Enabled, &line[1..]),
                b'*' => (ModState::Foreign, &line[1..]),
                _ => (ModState::Enabled, line),
            };

            let name = rest.trim();
            if name.is_empty() {
                continue;
            }
            if !seen.insert(name.to_string()) {
                continue;
            }

            list.entries.push(ModListEntry {
                state,
                name: name.to_string(),
            });
        }

        Ok(list)
    }

    /// Serialize back to `modlist.txt`, preserving the detected line ending.
    pub fn render(&self) -> String {
        let le = self.line_ending.as_str();
        let mut out = String::new();
        for line in &self.header {
            out.push_str(line);
            out.push_str(le);
        }
        for entry in &self.entries {
            out.push(match entry.state {
                ModState::Enabled => '+',
                ModState::Disabled => '-',
                ModState::Foreign => '*',
            });
            out.push_str(&entry.name);
            out.push_str(le);
        }
        out
    }

    /// Numeric priority for every entry, as MO2 computes it.
    ///
    /// Returns `(file_index, priority)` where `priority = n - 1 - file_index`.
    /// The first line of the file therefore has the highest priority.
    pub fn priorities(&self) -> Vec<(usize, i32)> {
        let n = self.entries.len() as i32;
        (0..self.entries.len())
            .map(|i| (i, n - 1 - i as i32))
            .collect()
    }

    pub fn count(&self, state: ModState) -> usize {
        self.entries.iter().filter(|e| e.state == state).count()
    }

    pub fn set_enabled(&mut self, name: &str, enabled: bool) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| !entry.foreign() && entry.name.eq_ignore_ascii_case(name))
        else {
            return false;
        };
        entry.state = if enabled {
            ModState::Enabled
        } else {
            ModState::Disabled
        };
        true
    }
}

impl fmt::Display for ModList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_prefixes() {
        let list = ModList::parse("+A\n-B\n*C\nD\n").unwrap();
        assert_eq!(list.entries.len(), 4);
        assert_eq!(list.entries[0].state, ModState::Enabled);
        assert_eq!(list.entries[1].state, ModState::Disabled);
        assert_eq!(list.entries[2].state, ModState::Foreign);
        assert_eq!(list.entries[3].state, ModState::Enabled);
        assert_eq!(list.entries[3].name, "D");
    }

    #[test]
    fn first_line_has_highest_priority() {
        let list = ModList::parse("+A\n+B\n+C\n").unwrap();
        assert_eq!(list.priorities(), vec![(0, 2), (1, 1), (2, 0)]);
    }

    #[test]
    fn ignores_comments_blank_lines_and_duplicates() {
        let list = ModList::parse("# header\n\n+A\n+A\n-B\n").unwrap();
        assert_eq!(list.header, vec!["# header"]);
        assert_eq!(list.entries.len(), 2);
        assert_eq!(list.entries[0].name, "A");
    }

    #[test]
    fn round_trip_preserves_crlf() {
        let input = "# header\r\n+A\r\n-B\r\n";
        let list = ModList::parse(input).unwrap();
        assert_eq!(list.to_string(), input);
    }

    #[test]
    fn round_trip_preserves_lf() {
        let input = "# header\n+A\n-B\n";
        let list = ModList::parse(input).unwrap();
        assert_eq!(list.to_string(), input);
    }
}
