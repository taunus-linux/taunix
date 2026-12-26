//! files.*: the home folder through libs/platform/fs (nothing hidden, no way out, links included).
use crate::methods::{ok, params};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::time::UNIX_EPOCH;
use taunus_companion_proto::api::{self, Entry, List, Listing, Rename};
use taunus_companion_proto::{Code, Error};
use taunus_fs::Root;

/// A page of a listing stays well under the longest line of the protocol.
const PAGE_BYTES: usize = 40 * 1024;

pub fn error(e: taunus_fs::Error) -> Error {
    use taunus_fs::Error as E;
    match e {
        E::Outside => Error::invalid("not a path of the home folder"),
        E::BadName => Error::invalid("that name cannot be used"),
        E::Exists(n) => Error::new(Code::Exists, format!("{n} is there already")),
        E::Io(t) => Error::failed(t),
        _ => Error::failed("not possible"),
    }
}

pub fn root() -> Result<Root, Error> {
    Root::home().map_err(error)
}

/// A path of the protocol (relative to home, "" is home) as a path below the root. Not checked
/// against links yet.
pub fn below(root: &Root, path: &str) -> Result<PathBuf, Error> {
    let p = Path::new(path);
    let plain = p
        .components()
        .all(|c| matches!(c, Component::Normal(n) if !n.as_encoded_bytes().starts_with(b".")));
    if !plain || path.contains('\0') {
        return Err(Error::invalid("not a path of the home folder"));
    }
    Ok(root.path().join(p))
}

/// An existing file or folder, links followed, if it may be read.
pub fn readable(root: &Root, path: &str) -> Result<PathBuf, Error> {
    let real = below(root, path)?.canonicalize().map_err(|_| Error::invalid("no such file"))?;
    if real == root.path() {
        return Ok(real);
    }
    // the folder check refuses hidden and outside; the name is checked by `item`
    root.item(&real).map_err(error)
}

fn entry(name: String, meta: &std::fs::Metadata) -> Entry {
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs());
    Entry { name, dir: meta.is_dir(), size: if meta.is_dir() { 0 } else { meta.len() }, mtime }
}

fn list(root: &Root, l: List) -> Result<Listing, Error> {
    let all = root.list(&below(root, &l.path)?).map_err(error)?;
    let mut page = Listing::default();
    let mut bytes = 0;
    for (i, e) in all.iter().enumerate().skip(l.offset as usize).filter(|(_, e)| !e.closed) {
        let one = Entry {
            name: e.name.clone(),
            dir: e.dir,
            size: if e.dir { 0 } else { e.size },
            mtime: e.modified.max(0) as u64,
        };
        bytes += one.name.len() * 2 + 64;
        if bytes > PAGE_BYTES {
            page.next = Some(i as u32);
            break;
        }
        page.entries.push(one);
    }
    Ok(page)
}

pub fn call(method: &str, p: Value) -> Result<Value, Error> {
    let root = root()?;
    match method {
        "files.list" => ok(list(&root, params(p)?)?),
        "files.stat" => {
            let at: api::Path = params(p)?;
            let real = readable(&root, &at.path)?;
            let name = Path::new(&at.path)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            ok(entry(name, &real.metadata().map_err(|e| Error::failed(e.to_string()))?))
        }
        "files.mkdir" => {
            let at: api::Path = params(p)?;
            let full = below(&root, &at.path)?;
            let (Some(dir), Some(name)) =
                (full.parent(), full.file_name().and_then(|n| n.to_str()))
            else {
                return Err(Error::invalid("no name"));
            };
            taunus_fs::mkdir(&root, dir, name).map_err(error)?;
            Ok(json!({}))
        }
        "files.rename" => {
            let r: Rename = params(p)?;
            taunus_fs::rename(&root, &below(&root, &r.path)?, &r.name).map_err(error)?;
            Ok(json!({}))
        }
        "files.delete" => {
            let at: api::Path = params(p)?;
            taunus_fs::delete(&root, &[below(&root, &at.path)?]).map_err(error)?;
            Ok(json!({}))
        }
        "files.thumb" => ok(crate::thumb::make(&root, params(p)?)?),
        _ => Err(Error::unsupported("unknown method")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stays_in_the_home_folder() {
        let d = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        std::fs::write(out.path().join("secret"), "x").unwrap();
        std::fs::create_dir(d.path().join("Pictures")).unwrap();
        std::fs::create_dir(d.path().join(".ssh")).unwrap();
        std::fs::write(d.path().join(".ssh/id"), "x").unwrap();
        std::fs::write(d.path().join("Pictures/a.txt"), "hello").unwrap();
        std::os::unix::fs::symlink(out.path(), d.path().join("away")).unwrap();
        std::os::unix::fs::symlink(d.path().join(".ssh/id"), d.path().join("key")).unwrap();
        let root = Root::new(d.path()).unwrap();
        for p in
            ["../x", "/etc/passwd", ".ssh/id", "Pictures/../.ssh/id", "away/secret", "key", "away"]
        {
            assert!(readable(&root, p).is_err(), "{p}");
        }
        assert!(readable(&root, "Pictures/a.txt").is_ok() && readable(&root, "").is_ok());
        let home = list(&root, List { path: String::new(), offset: 0 }).unwrap();
        assert_eq!(home.entries.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["Pictures"]);
        // a link is removed itself, never what it leads to
        assert!(taunus_fs::delete(&root, &[below(&root, "away/secret").unwrap()]).is_err());
        assert!(out.path().join("secret").exists());
    }

    #[test]
    fn long_folders_come_in_pages() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..900 {
            std::fs::write(d.path().join(format!("file-{i:04}.txt")), "").unwrap();
        }
        let root = Root::new(d.path()).unwrap();
        let mut seen = 0;
        let mut offset = 0;
        loop {
            let page = list(&root, List { path: String::new(), offset }).unwrap();
            assert!(serde_json::to_string(&page).unwrap().len() < 64 * 1024);
            seen += page.entries.len();
            match page.next {
                Some(n) => offset = n,
                None => break,
            }
        }
        assert_eq!(seen, 900);
    }
}
