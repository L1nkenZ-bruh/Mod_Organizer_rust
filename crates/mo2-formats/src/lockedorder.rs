use std::fmt;

use crate::line_ending::LineEnding;
use crate::strip_bom;

/// A single `name|priority` line from `lockedorder.txt`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockedEntry {
    pub name: String,
    pub priority: u32,
}

/// Contents of a profile's `lockedorder.txt`.
///
/// Format: `plugin.esp|priority`. Lines starting with `#` are comments. MO2
/// ignores invalid lines, so the parser does the same instead of failing.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LockedOrder {
    pub header: Vec<String>,
    pub entries: Vec<LockedEntry>,
    pub line_ending: LineEnding,
}

impl LockedOrder {
    pub fn parse(input: &str) -> Self {
        let input = strip_bom(input);
        let mut order = Self {
            line_ending: LineEnding::detect(input),
            ..Self::default()
        };

        for raw in input.lines() {
            let line = raw.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            if line.starts_with('#') {
                order.header.push(line.to_string());
                continue;
            }

            let Some((name, priority)) = line.split_once('|') else {
                continue;
            };
            let Ok(priority) = priority.trim().parse::<u32>() else {
                continue;
            };

            order.entries.push(LockedEntry {
                name: name.to_string(),
                priority,
            });
        }

        order
    }

    pub fn render(&self) -> String {
        let le = self.line_ending.as_str();
        let mut out = String::new();
        for line in &self.header {
            out.push_str(line);
            out.push_str(le);
        }
        for entry in &self.entries {
            out.push_str(&entry.name);
            out.push('|');
            out.push_str(&entry.priority.to_string());
            out.push_str(le);
        }
        out
    }
}

impl fmt::Display for LockedOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_lines_and_skips_invalid() {
        let order = LockedOrder::parse("# header\nA.esp|3\nbad line\nB.esp|notanumber\n");
        assert_eq!(order.entries.len(), 1);
        assert_eq!(order.entries[0].name, "A.esp");
        assert_eq!(order.entries[0].priority, 3);
    }
}
