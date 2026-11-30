use std::fmt;

use crate::line_ending::LineEnding;
use crate::strip_bom;

/// One physical line inside an INI section (or in the preamble).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IniLine {
    /// Empty line.
    Blank,
    /// Comment or unrecognized line, preserved verbatim.
    Comment(String),
    /// `key=value`, with the value kept exactly as written.
    KeyValue { key: String, value: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IniSection {
    pub name: String,
    pub lines: Vec<IniLine>,
}

/// A QSettings-style INI document.
///
/// This is **not** a generic INI parser: MO2 uses `QSettings`, which writes
/// `@ByteArray(...)`, `@Variant(...)`, quoted strings and `\xHH` escapes. The
/// document keeps raw values so an untouched file round-trips unchanged;
/// [`IniDocument::get_decoded`] returns a human-readable value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IniDocument {
    pub preamble: Vec<IniLine>,
    pub sections: Vec<IniSection>,
    pub line_ending: LineEnding,
}

impl IniDocument {
    pub fn parse(input: &str) -> Self {
        let input = strip_bom(input);
        let mut doc = Self {
            line_ending: LineEnding::detect(input),
            ..Self::default()
        };

        let mut current: Option<IniSection> = None;

        for raw in input.lines() {
            let line = raw.trim_end_matches('\r');

            let target = current
                .as_mut()
                .map(|s| &mut s.lines)
                .unwrap_or(&mut doc.preamble);

            if line.is_empty() {
                target.push(IniLine::Blank);
                continue;
            }
            if line.starts_with(';') || line.starts_with('#') {
                target.push(IniLine::Comment(line.to_string()));
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') && line.len() >= 2 {
                if let Some(section) = current.take() {
                    doc.sections.push(section);
                }
                current = Some(IniSection {
                    name: line[1..line.len() - 1].to_string(),
                    lines: Vec::new(),
                });
                continue;
            }
            if let Some(eq) = line.find('=') {
                target.push(IniLine::KeyValue {
                    key: line[..eq].trim().to_string(),
                    value: line[eq + 1..].to_string(),
                });
            } else {
                target.push(IniLine::Comment(line.to_string()));
            }
        }

        if let Some(section) = current {
            doc.sections.push(section);
        }

        doc
    }

    pub fn render(&self) -> String {
        let le = self.line_ending.as_str();
        let mut out = String::new();

        for line in &self.preamble {
            write_line(&mut out, line, le);
        }
        for section in &self.sections {
            out.push('[');
            out.push_str(&section.name);
            out.push(']');
            out.push_str(le);
            for line in &section.lines {
                write_line(&mut out, line, le);
            }
        }

        out
    }

    /// Raw value for `section/key`, exactly as stored.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        for s in self.sections.iter().filter(|s| s.name == section) {
            for line in &s.lines {
                if let IniLine::KeyValue { key: k, value } = line {
                    if k == key {
                        return Some(value);
                    }
                }
            }
        }
        None
    }

    /// Decoded value for `section/key`, with QSettings escapes resolved.
    pub fn get_decoded(&self, section: &str, key: &str) -> Option<String> {
        self.get(section, key).map(decode_qsettings_value)
    }

    /// Set a value, creating the section or key when needed.
    pub fn set(&mut self, section: &str, key: &str, value: &str) {
        let encoded = encode_qsettings_value(value);

        let target = match self.sections.iter_mut().find(|s| s.name == section) {
            Some(s) => s,
            None => {
                self.sections.push(IniSection {
                    name: section.to_string(),
                    lines: Vec::new(),
                });
                self.sections.last_mut().expect("just pushed")
            }
        };

        for line in &mut target.lines {
            if let IniLine::KeyValue { key: k, value: v } = line {
                if k == key {
                    *v = encoded;
                    return;
                }
            }
        }

        target.lines.push(IniLine::KeyValue {
            key: key.to_string(),
            value: encoded,
        });
    }
}

impl fmt::Display for IniDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.render())
    }
}

fn write_line(out: &mut String, line: &IniLine, le: &str) {
    match line {
        IniLine::Blank => out.push_str(le),
        IniLine::Comment(raw) => {
            out.push_str(raw);
            out.push_str(le);
        }
        IniLine::KeyValue { key, value } => {
            out.push_str(key);
            out.push('=');
            out.push_str(value);
            out.push_str(le);
        }
    }
}

/// Decode a value written by `QSettings`.
///
/// Handles quoted strings, `@ByteArray(...)`, `@String(...)` and the standard
/// backslash escapes. `@Variant(...)` is returned verbatim because it is binary
/// data whose exact bytes matter for round-tripping.
pub fn decode_qsettings_value(raw: &str) -> String {
    let raw = raw.trim_end_matches('\r');

    if let Some(inner) = raw
        .strip_prefix("@ByteArray(")
        .and_then(|s| s.strip_suffix(')'))
    {
        return unescape(inner);
    }
    if let Some(inner) = raw
        .strip_prefix("@String(")
        .and_then(|s| s.strip_suffix(')'))
    {
        return unescape(inner);
    }
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        return unescape(&raw[1..raw.len() - 1]);
    }

    raw.to_string()
}

fn unescape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();

    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }

        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some('"') => out.push('"'),
            Some('x') => {
                let hi = chars.next();
                let lo = chars.next();
                match (hi, lo) {
                    (Some(hi), Some(lo)) => {
                        let hex: String = [hi, lo].iter().collect();
                        match u8::from_str_radix(&hex, 16) {
                            Ok(byte) => out.push(byte as char),
                            Err(_) => {
                                out.push('\\');
                                out.push('x');
                                out.push(hi);
                                out.push(lo);
                            }
                        }
                    }
                    _ => out.push_str("\\x"),
                }
            }
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }

    out
}

/// Encode a value for `QSettings` when it has to be quoted.
pub fn encode_qsettings_value(value: &str) -> String {
    let needs_quotes = value.contains(['\n', '\r', '"', '\\'])
        || value.starts_with(' ')
        || value.ends_with(' ')
        || value.starts_with('[');

    if !needs_quotes {
        return value.to_string();
    }

    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_real_meta_shape() {
        let input = "\
[General]\r
gameName=SkyrimSE\r
modid=152264\r
category=\"-1,\"\r
color=@Variant(\\0\\0\\0\\x43\\0\\xff\\xff\\0\\0)\r
\r
[installedFiles]\r
1\\modid=0\r
size=1\r
";
        let doc = IniDocument::parse(input);
        assert_eq!(doc.to_string(), input);
        assert_eq!(
            doc.get_decoded("General", "modid").as_deref(),
            Some("152264")
        );
        assert_eq!(
            doc.get_decoded("General", "category").as_deref(),
            Some("-1,")
        );
        assert_eq!(
            doc.get("General", "color"),
            Some("@Variant(\\0\\0\\0\\x43\\0\\xff\\xff\\0\\0)")
        );
    }

    #[test]
    fn decodes_byte_array() {
        let doc = IniDocument::parse("[General]\nselected_profile=@ByteArray(Default)\n");
        assert_eq!(
            doc.get_decoded("General", "selected_profile").as_deref(),
            Some("Default")
        );
    }

    #[test]
    fn decodes_quoted_escapes() {
        assert_eq!(decode_qsettings_value("\"a\\nb\\\"c\""), "a\nb\"c");
    }

    #[test]
    fn set_updates_existing_key() {
        let mut doc = IniDocument::parse("[General]\nmodid=1\n");
        doc.set("General", "modid", "2");
        assert_eq!(doc.get_decoded("General", "modid").as_deref(), Some("2"));
    }
}
