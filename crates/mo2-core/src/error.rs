use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum CoreError {
    #[error("instance directory does not exist: {0}")]
    InstanceNotFound(PathBuf),

    #[error("profile directory does not exist: {0}")]
    ProfileNotFound(PathBuf),

    #[error("no profiles found in {0}")]
    NoProfiles(PathBuf),

    #[error("failed to read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },

    #[error("failed to parse {path}: {source}")]
    Parse {
        path: PathBuf,
        source: mo2_formats::ParseError,
    },
}
