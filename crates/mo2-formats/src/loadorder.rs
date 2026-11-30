use std::fmt;

use crate::line_ending::LineEnding;
use crate::strip_bom;

/// Contents of a profile's `loadorder.txt`.
///
/// Unlike `plugins.txt`, this file contains the full order, including official
/// masters. It is used as a fallback and by games that still use file times.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadOrder {
    pub header: Vec<String>,
    pub plugins: Vec<String>,
    pub line_ending: LineEnding,
}

impl LoadOrder {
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
            order.plugins.push(line.trim().to_string());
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
        for plugin in &self.plugins {
            out.push_str(plugin);
            out.push_str(le);
        }
        out
    }
}

impl fmt::Display for LoadOrder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let input = "# header\nSkyrim.esm\nUpdate.esm\n";
        assert_eq!(LoadOrder::parse(input).to_string(), input);
        assert_eq!(LoadOrder::parse(input).plugins.len(), 2);
    }
}
