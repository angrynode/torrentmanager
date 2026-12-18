use camino::{Utf8Path, Utf8PathBuf};
use serde::{Deserialize, Serialize};

use std::ops::Deref;
use std::path::Path;
use std::str::FromStr;

use super::*;

/// [NormalizedPath] with extra constraint that it contains no slashes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize, Hash, toasty::Embed)]
#[serde(into = "String", try_from = "String")]
pub struct NormalizedPathComponent(String);

impl NormalizedPathComponent {
    pub fn as_path(&self) -> &Utf8Path {
        Utf8Path::new(&self.0)
    }

    pub fn to_path_buf(&self) -> Utf8PathBuf {
        self.as_path().to_path_buf().clone()
    }

    pub fn as_str(&self) -> &str {
        self.as_ref()
    }
}

impl std::fmt::Display for NormalizedPathComponent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl FromStr for NormalizedPathComponent {
    type Err = NormalizeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.contains("/") {
            return Err(NormalizeError::new(
                Utf8PathBuf::from(s),
                NormalizeErrorKind::SlashForbidden,
            ));
        }

        if s == "." {
            return Err(NormalizeError::new(
                Utf8PathBuf::from(s),
                NormalizeErrorKind::CurrentDirNotAllowed,
            ));
        }

        let p = NormalizedPath::from_str(s)?;
        Ok(Self(p.to_string()))
    }
}

impl TryFrom<String> for NormalizedPathComponent {
    type Error = NormalizeError;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        Self::from_str(&s)
    }
}

impl TryFrom<Utf8PathBuf> for NormalizedPathComponent {
    type Error = NormalizeError;

    fn try_from(p: Utf8PathBuf) -> Result<Self, Self::Error> {
        Self::from_str(p.as_ref())
    }
}

impl From<NormalizedPathComponent> for String {
    fn from(p: NormalizedPathComponent) -> Self {
        p.to_string()
    }
}

impl Deref for NormalizedPathComponent {
    type Target = Utf8Path;
    fn deref(&self) -> &Utf8Path {
        self.as_path()
    }
}

impl AsRef<str> for NormalizedPathComponent {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl AsRef<Path> for NormalizedPathComponent {
    fn as_ref(&self) -> &Path {
        self.as_path().as_std_path()
    }
}
