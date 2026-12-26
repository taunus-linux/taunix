//! What a skill's signature covers: every file of its folder (but the signature), by path and
//! SHA-256. A file added, removed, renamed or changed gives another message, so the signature no
//! longer matches.
use sha2::{Digest, Sha256};
use std::path::Path;

const DOMAIN: &str = "taunus-skill-v1\n";

/// The bytes that are signed: the domain line, then `<sha256 hex> <path>` per file, sorted by path.
/// Links, devices and the like are refused (a bundle is plain files and folders).
pub fn message(dir: &Path) -> Result<Vec<u8>, String> {
    let mut files = Vec::new();
    walk(dir, "", &mut files)?;
    files.sort();
    if !files.iter().any(|(p, _)| p == crate::MANIFEST) {
        return Err(format!("no {} in {}", crate::MANIFEST, dir.display()));
    }
    let mut out = DOMAIN.as_bytes().to_vec();
    for (path, hash) in files {
        out.extend_from_slice(format!("{hash} {path}\n").as_bytes());
    }
    Ok(out)
}

fn walk(dir: &Path, prefix: &str, out: &mut Vec<(String, String)>) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for e in entries {
        let e = e.map_err(|e| e.to_string())?;
        let name =
            e.file_name().into_string().map_err(|_| "a file name is not UTF-8".to_string())?;
        if name.contains(['\n', ' ']) {
            return Err(format!("file name with a space or line break: {name:?}"));
        }
        let path = if prefix.is_empty() { name.clone() } else { format!("{prefix}/{name}") };
        let kind = e.file_type().map_err(|e| e.to_string())?;
        if kind.is_dir() {
            walk(&e.path(), &path, out)?;
        } else if kind.is_file() {
            if path != crate::SIG_FILE {
                let bytes = std::fs::read(e.path()).map_err(|e| format!("{path}: {e}"))?;
                out.push((path, hex(&Sha256::digest(&bytes))));
            }
        } else {
            return Err(format!("{path}: not a plain file"));
        }
    }
    Ok(())
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn covers_every_file_but_the_signature() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("skill.json"), "{}").unwrap();
        std::fs::create_dir(d.path().join("lib")).unwrap();
        std::fs::write(d.path().join("lib/a.rb"), "1").unwrap();
        let m = message(d.path()).unwrap();
        let text = String::from_utf8(m.clone()).unwrap();
        assert!(
            text.starts_with("taunus-skill-v1\n")
                && text.contains(" lib/a.rb\n")
                && text.contains(" skill.json\n")
        );
        std::fs::write(d.path().join("skill.sig"), "x").unwrap();
        assert_eq!(message(d.path()).unwrap(), m, "the signature itself is not covered");
        std::fs::write(d.path().join("lib/a.rb"), "2").unwrap();
        assert_ne!(message(d.path()).unwrap(), m);
    }

    #[test]
    fn refuses_links_and_needs_a_manifest() {
        let d = tempfile::tempdir().unwrap();
        assert!(message(d.path()).is_err());
        std::fs::write(d.path().join("skill.json"), "{}").unwrap();
        std::os::unix::fs::symlink("/etc/passwd", d.path().join("x")).unwrap();
        assert!(message(d.path()).is_err());
    }
}
