use dioxus::prelude::*;
use dioxus_router::{FromRouteSegments, ToRouteSegments};
use serde::{Deserialize, Serialize};
use std::path::{self, PathBuf};

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct TypstFileMetaData {
    pub tags: Vec<String>,
    pub links: Vec<String>,
    pub path: TypstFilePath,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Flashcard {
    pub id: String,
    pub source: TypstFilePath,
    pub tags: Vec<String>,
    pub question_html: String,
    pub answer_html: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct ReviewDeck {
    pub cards: Vec<Flashcard>,
    pub skipped_notes: Vec<String>,
}
use std::{fmt, path::Path};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypstFilePath(pub PathBuf);

impl TypstFilePath {
    pub fn as_path(&self) -> &Path {
        &self.0
    }

    pub fn into_path_buf(self) -> PathBuf {
        self.0
    }

    pub fn as_local(&self) -> &Path {
        self.0.strip_prefix("/").unwrap_or(&self.0)
    }

    pub fn display(&self) -> String {
        self.0
            .components()
            .filter_map(|component| match component {
                path::Component::Prefix(_) | path::Component::RootDir | path::Component::CurDir => {
                    None
                }
                other => Some(other),
            })
            .collect::<PathBuf>()
            .display()
            .to_string()
    }
}

impl From<PathBuf> for TypstFilePath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<TypstFilePath> for PathBuf {
    fn from(path: TypstFilePath) -> Self {
        path.0
    }
}

impl fmt::Display for TypstFilePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.display_route_segments(f)
    }
}

impl ToRouteSegments for TypstFilePath {
    fn display_route_segments(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .filter(|v| !v.is_empty())
            .try_for_each(|part| write!(f, "/{part}"))
    }
}

impl FromRouteSegments for TypstFilePath {
    type Err = std::convert::Infallible;

    fn from_route_segments(segments: &[&str]) -> Result<Self, Self::Err> {
        Ok(Self(segments.iter().collect()))
    }
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum ServerEvent {
    FileUpdate(ServerFnResult<String>),
    FileFocused(TypstFilePath),
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub enum ClientEvent {
    FileMoved(TypstFilePath),
    Follow,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CardHistory {
    pub due: u64,
    pub interval_days: u64,
    pub missed: bool,
}

pub type ReviewHistory = std::collections::BTreeMap<String, CardHistory>;

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub enum Grade {
    Again,
    Medium,
    Known,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReviewMode {
    All,
    Missed,
    #[default]
    Spaced,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewSettings {
    pub group: String,
    pub mode: ReviewMode,
    pub show_source: bool,
    // Each step doubles frequency. Step 2 is the original schedule.
    pub speed: u8,
}

impl Default for ReviewSettings {
    fn default() -> Self {
        Self {
            group: String::new(),
            mode: ReviewMode::Spaced,
            show_source: true,
            speed: 2,
        }
    }
}

impl ReviewSettings {
    pub fn delay(&self, seconds: u64) -> u64 {
        seconds * 4 / (1 << self.speed.min(4))
    }
}
