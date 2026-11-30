use std::fmt;

use crate::line_ending::LineEnding;
use crate::strip_bom;

/// Contents of a profile's `archives.txt`.
///
/// One archive name per line. MO2 writes only the archives that are active for
/// the profile.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Archives {
    pub header: Vec<String>,
    pub entries: Vec<String>,
    pub line_ending: LineEnding,
}

impl Archives {
    pub fn parse(input: &str) -> Self {
        let input = strip_bom(input);
        let mut archives = Self {
            line_ending: LineEnding::detect(input),
            ..Self::default()
        };

        for raw in input.lines() {
            let line = raw.trim_end_matches('\r');
            if line.is_empty() {
                continue;
            }
            if line.starts_with('#') {
                archives.header.push(line.to_string());
                continue;
            }
            archives.entries.push(line.trim().to_string());
        }

        archives
    }

    pub fn render(&self) -> String {
        let le = self.line_ending.as_str();
        let mut out = String::new();
        for line in &self.header {
            out.push_str(line);
            out.push_str(le);
        }
        for entry in &self.entries {
            out.push_str(entry);
            out.push_str(le);
        }
        out
    }
}

impl fmt::Display for Archives {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}
