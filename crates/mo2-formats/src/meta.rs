use crate::ini::IniDocument;

/// Typed view of a mod's `meta.ini`.
///
/// Only the fields needed by the core are extracted. Unknown keys are preserved
/// by the underlying [`IniDocument`], so writing the document back keeps them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModMeta {
    pub game_name: Option<String>,
    pub mod_id: Option<u64>,
    pub version: Option<String>,
    pub newest_version: Option<String>,
    pub category: Option<String>,
    pub installation_file: Option<String>,
    pub repository: Option<String>,
    pub nexus_category: Option<i32>,
    pub endorsed: Option<bool>,
    pub tracked: Option<bool>,
}

impl ModMeta {
    pub fn parse(input: &str) -> Self {
        Self::from_ini(&IniDocument::parse(input))
    }

    pub fn from_ini(doc: &IniDocument) -> Self {
        let get = |key: &str| doc.get_decoded("General", key).and_then(non_empty);

        Self {
            game_name: get("gameName"),
            mod_id: get("modid").and_then(|v| v.trim().parse().ok()),
            version: get("version"),
            newest_version: get("newestVersion"),
            category: get("category"),
            installation_file: get("installationFile"),
            repository: get("repository"),
            nexus_category: get("nexusCategory").and_then(|v| v.trim().parse().ok()),
            endorsed: get("endorsed").map(|v| truthy(&v)),
            tracked: get("tracked").map(|v| truthy(&v)),
        }
    }
}

fn non_empty(value: String) -> Option<String> {
    if value.is_empty() {
        None
    } else {
        Some(value)
    }
}

fn truthy(value: &str) -> bool {
    value == "1" || value.eq_ignore_ascii_case("true")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_general_section() {
        let meta =
            ModMeta::parse("[General]\ngameName=SkyrimSE\nmodid=42\nversion=1.2.3\nendorsed=1\n");
        assert_eq!(meta.game_name.as_deref(), Some("SkyrimSE"));
        assert_eq!(meta.mod_id, Some(42));
        assert_eq!(meta.version.as_deref(), Some("1.2.3"));
        assert_eq!(meta.endorsed, Some(true));
    }
}
