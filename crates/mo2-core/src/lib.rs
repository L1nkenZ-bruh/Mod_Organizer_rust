//! Core domain model for a Mod Organizer 2 instance.
//!
//! Phase 1 scope: read an existing instance, resolve mod priorities and plugin
//! order, and expose the result. Nothing here writes to the instance.

mod error;
mod instance;
mod profile;
mod tree;

pub use error::CoreError;
pub use instance::Instance;
pub use profile::{PluginOrderEntry, ProfilePaths, ProfileSnapshot, ProfileStats, ResolvedMod};
pub use tree::{
    plan_origins, ConflictOrigin, ConflictRow, ConflictState, DirNode, FileId, FileNode, FileTree,
    ModConflictSummary, NodeId, Origin, OriginId, OriginKind, OriginSpec, Origins, TreeOptions,
    TreeProgress, TreeSummary,
};

use std::path::Path;

/// Read a text file as UTF-8, replacing invalid sequences.
///
/// Missing files return an empty string: a profile may legitimately lack
/// optional files such as `lockedorder.txt` or `archives.txt`.
pub(crate) fn read_text(path: &Path) -> Result<String, CoreError> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(source) => Err(CoreError::Io {
            path: path.to_path_buf(),
            source,
        }),
    }
}
