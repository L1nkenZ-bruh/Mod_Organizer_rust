/// Line ending used by a file.
///
/// MO2 is inconsistent: `modlist.txt` and `ModOrganizer.ini` are CRLF on
/// Windows, while `plugins.txt` is written by the game with LF. Parsers detect
/// the original ending and writers reproduce it, so a read/write cycle does not
/// rewrite the whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LineEnding {
    #[default]
    Lf,
    Crlf,
}

impl LineEnding {
    pub fn detect(input: &str) -> Self {
        if input.contains("\r\n") {
            Self::Crlf
        } else {
            Self::Lf
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Lf => "\n",
            Self::Crlf => "\r\n",
        }
    }
}
