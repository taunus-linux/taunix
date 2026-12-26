//! files.*: paths are relative to the home folder ("" is home itself); no `..`, no names starting
//! with a dot.
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub dir: bool,
    pub size: u64,
    /// seconds since 1970
    pub mtime: u64,
}

/// `files.list`; ask again with `offset` = `next` while there is one.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub path: String,
    #[serde(default)]
    pub offset: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Listing {
    /// folders first, then by name
    pub entries: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u32>,
}

/// `files.stat` (result: [`Entry`]), `files.mkdir`, `files.delete` (folders with their content).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Path {
    pub path: String,
}

/// `files.rename`: `name` is the new name in the same folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Rename {
    pub path: String,
    pub name: String,
}

/// The largest `files.thumb` edge (pixels).
pub const MAX_THUMB: u32 = 256;

/// `files.thumb`
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ThumbRequest {
    pub path: String,
    pub size: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Thumb {
    /// "image/jpeg"
    pub mime: String,
    /// base64
    pub data: String,
}
