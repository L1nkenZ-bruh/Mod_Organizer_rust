//! Parsers and writers for the file formats used by Mod Organizer 2.
//!
//! The crate is deliberately dependency-free: it is the bottom of the
//! workspace and should stay cheap to compile and easy to audit.

pub mod archives;
pub mod error;
pub mod ini;
pub mod line_ending;
pub mod loadorder;
pub mod lockedorder;
pub mod meta;
pub mod modlist;
pub mod plugins;

pub use archives::Archives;
pub use error::ParseError;
pub use ini::IniDocument;
pub use line_ending::LineEnding;
pub use loadorder::LoadOrder;
pub use lockedorder::{LockedEntry, LockedOrder};
pub use meta::ModMeta;
pub use modlist::{ModList, ModListEntry, ModState};
pub use plugins::{PluginEntry, PluginList};

/// Strip a UTF-8 byte order mark, if present.
pub(crate) fn strip_bom(input: &str) -> &str {
    input.strip_prefix('\u{feff}').unwrap_or(input)
}
