//! The models on the device: `<data>/models/vosk/<code>/` holds an unpacked model (its `conf/` and `am/`);
//! a download unpacks into `<code>.part/` and renames it when complete.
use crate::catalog::{find, Model, MODELS};
use std::io::Read;
use std::path::{Path, PathBuf};
use taunus_core::settings::Settings;

pub fn dir() -> PathBuf {
    taunus_core::paths::data_dir().join("models").join("vosk")
}

/// Codes of the models on the device (in catalog order).
pub fn installed(dir: &Path) -> Vec<&'static str> {
    MODELS.iter().filter(|m| complete(&dir.join(m.code))).map(|m| m.code).collect()
}

fn complete(p: &Path) -> bool {
    p.join("am").is_dir() && p.join("conf").is_dir()
}

/// At most this many languages listen at once (each question goes to all of them; the surest wins).
pub const MAX_ACTIVE: usize = 2;

/// The languages in use: the chosen ones that are on the device (at most `MAX_ACTIVE`), else the device
/// language's, else English, else the first there is.
pub fn active(dir: &Path, chosen: &[String], device_lang: &str) -> Vec<&'static str> {
    let have = installed(dir);
    let mut out: Vec<&'static str> = Vec::new();
    for c in chosen {
        if let Some(c) = have.iter().find(|h| **h == c.as_str()) {
            if !out.contains(c) && out.len() < MAX_ACTIVE {
                out.push(c);
            }
        }
    }
    if out.is_empty() {
        let base = device_lang.split(['-', '_']).next().unwrap_or("");
        out.extend(
            [device_lang, base, "en"]
                .into_iter()
                .find_map(|c| have.iter().find(|h| **h == c).copied())
                .or(have.first().copied()),
        );
    }
    out
}

/// settings.json `speech_languages`: what the user chose (may name models that are not on the device).
pub fn chosen(s: &Settings) -> Vec<String> {
    s.get("speech_languages")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|c| c.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// The languages in use now and their model folders (what taunus-voice loads).
pub fn in_use() -> Vec<(&'static str, PathBuf)> {
    let d = dir();
    active(&d, &chosen(&Settings::load()), &taunus_i18n::current())
        .into_iter()
        .map(|c| (c, d.join(c)))
        .collect()
}

/// Bytes so far and in all (0 = not known yet).
pub type Progress<'a> = &'a mut dyn FnMut(u64, u64) -> bool;

/// Downloads and unpacks `m` into `dir/<code>`. `progress` returning false stops it.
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
    let _ = std::fs::remove_dir_all(&part);
    for i in 0..z.len() {
        let mut e = z.by_index(i).map_err(|e| e.to_string())?;
        // enclosed_name refuses ../ and absolute paths
        let Some(name) = e.enclosed_name() else { continue };
        let rel: PathBuf = name.components().skip(1).collect();
        if rel.as_os_str().is_empty() {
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

/// Takes `code` in or out of the languages in use (from those in use now). False: not possible (already
/// `MAX_ACTIVE`, or it is the last one).
pub fn set_active(code: &str, on: bool) -> Result<bool, String> {
    let d = dir();
    let mut list: Vec<String> = active(&d, &chosen(&Settings::load()), &taunus_i18n::current())
        .into_iter()
        .map(str::to_string)
        .collect();
    let has = list.iter().any(|c| c == code);
    if on && !has {
        if list.len() >= MAX_ACTIVE || !installed(&d).contains(&code) {
            return Ok(false);
        }
        list.push(code.to_string());
    } else if !on && has {
        if list.len() == 1 {
            return Ok(false);
        }
        list.retain(|c| c != code);
    }
    Settings::save([("speech_languages".to_string(), list.into())]).map_err(|e| e.to_string())?;
    Ok(true)
}

pub fn remove(dir: &Path, code: &str) -> Result<(), String> {
    let m = find(code).ok_or("unknown language")?;
    std::fs::remove_dir_all(dir.join(m.code)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(installed(t.path()), ["de"]);
        remove(t.path(), "de").unwrap();
        assert!(installed(t.path()).is_empty());
    }

    #[test]
    fn which_models() {
        let t = tempfile::tempdir().unwrap();
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(active(t.path(), &[], "de").is_empty());
        for c in ["en", "fr", "it"] {
            std::fs::create_dir_all(t.path().join(c).join("am")).unwrap();
            std::fs::create_dir_all(t.path().join(c).join("conf")).unwrap();
        }
        assert_eq!(active(t.path(), &[], "de"), ["en"], "no German: English");
        assert_eq!(active(t.path(), &[], "fr-FR"), ["fr"], "the device language");
        assert_eq!(active(t.path(), &v(&["fr", "it"]), "en"), ["fr", "it"], "the chosen ones");
        assert_eq!(active(t.path(), &v(&["fr", "it", "en"]), "en"), ["fr", "it"], "two at most");
        assert_eq!(active(t.path(), &v(&["de", "it"]), "xx"), ["it"], "chosen but not there");
        assert_eq!(active(t.path(), &v(&["de"]), "xx"), ["en"]);
    }

    #[test]
    fn catalog_is_sane() {
        let mut codes: Vec<_> = MODELS.iter().map(|m| m.code).collect();
        codes.dedup();
        assert_eq!(codes.len(), MODELS.len());
        assert!(MODELS.iter().all(|m| m.file.starts_with("vosk-model-small-")));
    }
}
