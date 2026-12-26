//! Copy and move. Everything is checked before the first byte; a copy is written beside its target
//! under a hidden name and renamed when it is complete, so a failed or cancelled one leaves nothing
//! behind.
mod copy;
#[cfg(test)]
mod tests;

use crate::ops::{remove, rename_new};
use crate::root::Root;
use crate::{Error, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum OnClash {
    /// stop with `Error::Exists`
    Fail,
    Skip,
    /// "name (2)"
    KeepBoth,
    /// files only; a folder on either side is `Error::Exists`
    Replace,
}

/// A name that is taken in the destination.
#[derive(Debug, PartialEq)]
pub struct Clash {
    pub name: String,
    /// `OnClash::Replace` may be offered
    pub replaceable: bool,
}

pub struct Progress<'a> {
    pub done: u64,
    pub total: u64,
    pub name: &'a str,
}

fn is_dir(p: &Path) -> bool {
    p.symlink_metadata().is_ok_and(|m| m.is_dir())
}

/// The checked sources and destination.
fn check(root: &Root, sources: &[PathBuf], dest: &Path) -> Result<(Vec<PathBuf>, PathBuf)> {
    let dest = root.dir(dest)?;
    let sources: Vec<PathBuf> = sources.iter().map(|s| root.item(s)).collect::<Result<_>>()?;
    if sources.iter().any(|s| is_dir(s) && dest.starts_with(s)) {
        return Err(Error::IntoItself);
    }
    Ok((sources, dest))
}

/// What the user has to be asked about before `transfer`. Fails like it on a bad source or
/// destination.
pub fn clashes(root: &Root, sources: &[PathBuf], dest: &Path) -> Result<Vec<Clash>> {
    let (sources, dest) = check(root, sources, dest)?;
    Ok(sources
        .iter()
        .filter_map(|s| {
            let target = dest.join(s.file_name()?);
            // onto itself is no clash: a move does nothing, a copy gets a new name
            (target != *s && target.symlink_metadata().is_ok()).then(|| Clash {
                name: s.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                replaceable: !is_dir(s) && !is_dir(&target),
            })
        })
        .collect())
}

/// The first of "name (2).ext", "name (3).ext", ... that is free.
fn free_name(dest: &Path, source: &Path) -> Result<PathBuf> {
    let name = source.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 && !is_dir(source) => name.split_at(i),
        _ => (name.as_str(), ""),
    };
    (2..10_000)
        .map(|n| dest.join(format!("{stem} ({n}){ext}")))
        .find(|p| p.symlink_metadata().is_err())
        .ok_or_else(|| Error::Exists(name.clone()))
}

fn part_name(dest: &Path) -> PathBuf {
    static N: AtomicU64 = AtomicU64::new(0);
    dest.join(format!(".taunus-part-{}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed)))
}

/// Where `source` goes in `dest`, and whether it replaces what is there; None: nothing to do.
fn target_for(
    dest: &Path,
    source: &Path,
    mv: bool,
    on_clash: OnClash,
) -> Result<Option<(PathBuf, bool)>> {
    let Some(name) = source.file_name() else { return Ok(None) };
    let target = dest.join(name);
    if target == source {
        return if mv { Ok(None) } else { Ok(Some((free_name(dest, source)?, false))) };
    }
    if target.symlink_metadata().is_err() {
        return Ok(Some((target, false)));
    }
    match on_clash {
        OnClash::Skip => Ok(None),
        OnClash::KeepBoth => Ok(Some((free_name(dest, source)?, false))),
        OnClash::Replace if !is_dir(source) && !is_dir(&target) => Ok(Some((target, true))),
        OnClash::Replace | OnClash::Fail => Err(Error::Exists(name.to_string_lossy().into_owned())),
    }
}

/// Removes an unfinished copy. The caller reports why it is unfinished; this only says what stayed.
fn discard(part: &Path) {
    match remove(part) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("left behind {}: {e}", part.display())
        }
        _ => {}
    }
}

/// Move or copy one checked source to `target`.
fn put(job: &mut copy::Job, source: &Path, target: &Path, replace: bool, mv: bool) -> Result<()> {
    let publish = |from: &Path| {
        if replace {
            std::fs::rename(from, target)
        } else {
            rename_new(from, target)
        }
    };
    if mv {
        match publish(source) {
            Ok(()) => return Ok(()),
            // another file system: copy, then remove the source
            Err(e) if e.raw_os_error() == Some(libc::EXDEV) => {
                job.total += copy::bytes_below(source)
            }
            Err(e) => return Err(Error::io(target, e)),
        }
    }
    let Some(dest) = target.parent() else { return Err(Error::Outside) };
    let part = part_name(dest);
    let copied =
        job.copy(source, &part).and_then(|()| publish(&part).map_err(|e| Error::io(target, e)));
    if let Err(e) = copied {
        discard(&part);
        return Err(e);
    }
    if mv {
        remove(source).map_err(|e| Error::io(source, e))?;
    }
    Ok(())
}

/// Copy (or with `mv` move) `sources` into the folder `dest`. `progress` is called while bytes are
/// copied. Stops at the first failure (also `Error::Cancelled` once `cancel` is set): what was done
/// before it stays.
pub fn transfer(
    root: &Root,
    sources: &[PathBuf],
    dest: &Path,
    mv: bool,
    on_clash: OnClash,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> Result<()> {
    let (sources, dest) = check(root, sources, dest)?;
    let total = if mv { 0 } else { sources.iter().map(|s| copy::bytes_below(s)).sum() };
    let mut job = copy::Job { cancel, progress, done: 0, total };
    for source in &sources {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::Cancelled);
        }
        if let Some((target, replace)) = target_for(&dest, source, mv, on_clash)? {
            put(&mut job, source, &target, replace, mv)?;
        }
    }
    Ok(())
}
