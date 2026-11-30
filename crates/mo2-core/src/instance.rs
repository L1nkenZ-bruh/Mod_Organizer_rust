use std::path::{Path, PathBuf};

use mo2_formats::IniDocument;

use crate::error::CoreError;
use crate::profile::ProfilePaths;
use crate::read_text;

/// A Mod Organizer 2 instance directory (`E:\MO2` in the reference setup).
#[derive(Debug, Clone)]
pub struct Instance {
    root: PathBuf,
}

impl Instance {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, CoreError> {
        let root = root.into();
        if !root.is_dir() {
            return Err(CoreError::InstanceNotFound(root));
        }
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn mods_dir(&self) -> PathBuf {
        self.root.join("mods")
    }

    pub fn profiles_dir(&self) -> PathBuf {
        self.root.join("profiles")
    }

    pub fn downloads_dir(&self) -> PathBuf {
        self.root.join("downloads")
    }

    pub fn overwrite_dir(&self) -> PathBuf {
        self.root.join("overwrite")
    }

    pub fn ini_path(&self) -> PathBuf {
        self.root.join("ModOrganizer.ini")
    }

    /// Game `Data` directory, read from `gamePath` in `ModOrganizer.ini`.
    ///
    /// Returns `None` when the setting is absent or the directory does not
    /// exist. The instance itself does not store the game path anywhere else.
    pub fn game_data_dir(&self) -> Result<Option<PathBuf>, CoreError> {
        let ini_path = self.ini_path();
        if !ini_path.is_file() {
            return Ok(None);
        }

        let text = read_text(&ini_path)?;
        let doc = IniDocument::parse(&text);
        let Some(game_path) = doc.get_decoded("General", "gamePath") else {
            return Ok(None);
        };

        let game_path = PathBuf::from(game_path.trim());
        if game_path.as_os_str().is_empty() {
            return Ok(None);
        }

        let data = game_path.join("Data");
        Ok(data.is_dir().then_some(data))
    }

    /// Profile directory names, sorted case-insensitively.
    pub fn profile_names(&self) -> Result<Vec<String>, CoreError> {
        let dir = self.profiles_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }

        let read = std::fs::read_dir(&dir).map_err(|source| CoreError::Io {
            path: dir.clone(),
            source,
        })?;

        let mut names = Vec::new();
        for entry in read {
            let entry = entry.map_err(|source| CoreError::Io {
                path: dir.clone(),
                source,
            })?;
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.starts_with('.') {
                    names.push(name);
                }
            }
        }

        names.sort_by_key(|a| a.to_ascii_lowercase());
        Ok(names)
    }

    /// Profile selected in `ModOrganizer.ini`, or a sensible fallback.
    pub fn default_profile(&self) -> Result<String, CoreError> {
        let ini_path = self.ini_path();
        let text = read_text(&ini_path)?;
        if !text.is_empty() {
            let doc = IniDocument::parse(&text);
            if let Some(value) = doc.get_decoded("General", "selected_profile") {
                let value = value.trim();
                if !value.is_empty() {
                    return Ok(value.to_string());
                }
            }
        }

        let mut names = self.profile_names()?;
        if names.len() == 1 {
            return Ok(names.remove(0));
        }
        if let Some(name) = names.iter().find(|n| n.eq_ignore_ascii_case("Default")) {
            return Ok(name.clone());
        }
        names
            .into_iter()
            .next()
            .ok_or_else(|| CoreError::NoProfiles(self.profiles_dir()))
    }

    pub fn profile(&self, name: &str) -> Result<ProfilePaths, CoreError> {
        let dir = self.profiles_dir().join(name);
        if !dir.is_dir() {
            return Err(CoreError::ProfileNotFound(dir));
        }
        Ok(ProfilePaths::new(name.to_string(), dir))
    }

    /// Names of directories under `mods/`, sorted case-insensitively.
    ///
    /// This is dynamic by design: the number of mods is whatever the instance
    /// currently contains, never a constant.
    pub fn mods_on_disk(&self) -> Result<Vec<String>, CoreError> {
        let dir = self.mods_dir();
        if !dir.is_dir() {
            return Ok(Vec::new());
        }

        let read = std::fs::read_dir(&dir).map_err(|source| CoreError::Io {
            path: dir.clone(),
            source,
        })?;

        let mut names = Vec::new();
        for entry in read {
            let entry = entry.map_err(|source| CoreError::Io {
                path: dir.clone(),
                source,
            })?;
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }

        names.sort_by_key(|a| a.to_ascii_lowercase());
        Ok(names)
    }
}
