//! Reading the kernel's file trees. Missing or unreadable entries read as empty: what is there
//! depends on the hardware, and processes come and go.
use std::path::{Path, PathBuf};

pub(crate) fn first_line(p: &Path) -> String {
    std::fs::read_to_string(p)
        .ok()
        .and_then(|s| s.lines().next().map(|l| l.trim().to_string()))
        .unwrap_or_default()
}

pub(crate) fn entries(p: &Path) -> Vec<PathBuf> {
    let mut v: Vec<_> =
        std::fs::read_dir(p).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default();
    v.sort();
    v
}
