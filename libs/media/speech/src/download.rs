//! Fetching files, and a model's archive: it unpacks into `<code>.part/`, renamed when complete.
use crate::catalog::Model;
use crate::store::complete;
use std::io::Read;
use std::path::{Component, Path, PathBuf};

/// Bytes so far and in all (0 = not known yet).
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

/// Downloads and unpacks `m` into `dir/<code>`. `progress` returning false stops it. Err: a message
/// for the user (server, network, disk, not a model, stopped).
pub fn download(dir: &Path, m: &Model, progress: Progress) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let zip_path = dir.join(format!("{}.zip.part", m.code));
    fetch(&m.url(), &zip_path, progress)?;
    let r = unpack(&zip_path, dir, m);
    let _ = std::fs::remove_file(&zip_path);
    r
}

pub(crate) fn fetch(url: &str, to: &Path, progress: Progress) -> Result<(), String> {
    let ag: ureq::Agent = ureq::Agent::config_builder()
        .timeout_connect(Some(std::time::Duration::from_secs(15)))
        .build()
        .into();
    let mut r = ag.get(url).call().map_err(|e| match e {
        ureq::Error::StatusCode(c) => format!("the server answered {c}"),
        _ => "no connection to the internet".to_string(),
    })?;
    let total = r
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = r.body_mut().with_config().limit(1 << 30).reader();
    let mut f = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let (mut buf, mut got) = (vec![0u8; 1 << 16], 0u64);
    loop {
        let n = body.read(&mut buf).map_err(|_| "the download broke off".to_string())?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut f, &buf[..n]).map_err(|e| e.to_string())?;
        got += n as u64;
        if !progress(got, total) {
            return Err("stopped".into());
        }
    }
    if total > 0 && got != total {
        return Err("the download broke off".into());
    }
    Ok(())
}

/// The archive holds `<file>/...`; its contents go to `dir/<code>/`.
fn unpack(zip_path: &Path, dir: &Path, m: &Model) -> Result<(), String> {
    let f = std::fs::File::open(zip_path).map_err(|e| e.to_string())?;
    let mut z = zip::ZipArchive::new(f).map_err(|e| format!("not a model archive: {e}"))?;
    let part = dir.join(format!("{}.part", m.code));
    remove_stale(&part).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        // enclosed_name refuses absolute paths and ../ out of the archive
        let Some(name) = e.enclosed_name() else { continue };
        let rel: PathBuf = name.components().skip(1).collect();
        // it lets `top/../x` through, which would leave `part` once `top` is dropped
        let inside = rel.components().all(|c| matches!(c, Component::Normal(_)));
        if !inside || rel.as_os_str().is_empty() {
            continue;
        }
        let out = part.join(rel);
        if e.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
        } else {
            std::fs::create_dir_all(out.parent().unwrap()).map_err(|e| e.to_string())?;
            let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
            std::io::copy(&mut e, &mut w).map_err(|e| e.to_string())?;
        }
    }
    if !complete(&part) {
        let _ = std::fs::remove_dir_all(&part);
        return Err("the archive is not a speech model".into());
    }
    let to = dir.join(m.code);
    let _ = std::fs::remove_dir_all(&to);
    std::fs::rename(&part, &to).map_err(|e| e.to_string())
}

/// Removes what an earlier, broken off unpack left.
fn remove_stale(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::find;
    use crate::store::{installed, remove};
    use std::io::Write;

    fn fake_zip(path: &Path, top: &str) {
        let mut z = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
        let o = zip::write::SimpleFileOptions::default();
        z.add_directory(format!("{top}/"), o).unwrap();
        for f in ["am/final.mdl", "conf/model.conf", "README"] {
            z.start_file(format!("{top}/{f}"), o).unwrap();
            z.write_all(b"x").unwrap();
        }
        z.start_file("../evil", o).unwrap();
        z.start_file(format!("{top}/../sibling"), o).unwrap();
        z.finish().unwrap();
    }

    #[test]
    fn unpacks_into_the_code_folder() {
        let t = tempfile::tempdir().unwrap();
        let de = find("de").unwrap();
        let zp = t.path().join("de.zip.part");
        fake_zip(&zp, de.file);
        unpack(&zp, t.path(), de).unwrap();
        assert!(t.path().join("de/am/final.mdl").exists());
        assert!(!t.path().parent().unwrap().join("evil").exists());
        assert!(!t.path().join("sibling").exists());
        assert_eq!(installed(t.path()), ["de"]);
        remove(t.path(), "de").unwrap();
        assert!(installed(t.path()).is_empty());
    }
}
