//! The assistant's skills (skills/<id>/, docs/SKILLS.md): signed with the build machine's skill key
//! and staged to /usr/share/taunus/skills. taunus-skillsd loads only bundles this key signed
//! (public half in image/rootfs). No key: the skills are left out, with a warning.
use crate::config::Config;
use crate::programs::install;
use crate::run::{self, say, Result};
use std::path::{Path, PathBuf};
use std::process::Command;

const PUBLIC: &str = "image/rootfs/usr/share/taunus/skill-key.pub";

fn private() -> Result<PathBuf> {
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    Ok(Path::new(&home).join(".config/taunus/skill-signing.pem"))
}

/// `cargo xtask skill-key`: make the signing key (once) and write its public half into the image.
pub fn key(c: &Config) -> Result<()> {
    let pem = private()?;
    if !pem.exists() {
        let dir = pem.parent().ok_or("skill key: no directory")?;
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        run::run(
            Command::new("sh")
                .arg("-c")
                .arg("umask 077 && openssl genpkey -algorithm ed25519 -out \"$1\"")
                .arg("sh")
                .arg(&pem),
        )?;
        say(&format!(
            "new skill key {} (keep it out of the repository; back it up)",
            pem.display()
        ));
    }
    let der = Command::new("openssl")
        .args(["pkey", "-pubout", "-outform", "DER", "-in"])
        .arg(&pem)
        .output()
        .map_err(|e| e.to_string())?;
    if !der.status.success() || der.stdout.len() < 32 {
        return Err("openssl could not read the skill key".into());
    }
    let public = base64(&der.stdout[der.stdout.len() - 32..]);
    std::fs::write(c.root.join(PUBLIC), format!("{public}\n")).map_err(|e| e.to_string())?;
    say(&format!("public skill key -> {PUBLIC}"));
    Ok(())
}

/// Remove a directory and what is in it; false when there was none.
fn remove_tree(dir: &Path) -> Result<bool> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(format!("{}: {e}", dir.display())),
    }
}

/// Sign and stage every skill; true when one changed.
pub fn stage(c: &Config) -> Result<bool> {
    let to = c.stage("usr/share/taunus/skills");
    let pem = private()?;
    if !pem.exists() {
        say(&format!(
            "warning: no skill key ({}; cargo xtask skill-key): no skills in the image",
            pem.display()
        ));
        return remove_tree(&to);
    }
    let src = c.root.join("skills");
    let mut ids: Vec<String> = std::fs::read_dir(&src)
        .map_err(|e| format!("{}: {e}", src.display()))?
        .flatten()
        .filter(|e| e.path().join(taunus_skills_api::MANIFEST).is_file())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    ids.sort();
    let mut changed = false;
    for id in &ids {
        let to = to.join(id);
        changed |= copy(&src.join(id), &to)?;
        // signed is what was staged: the skill without its repository's files
        let message = taunus_skills_api::bundle::message(&to).map_err(|e| format!("{id}: {e}"))?;
        let sig = sign(&pem, &message)?;
        let sig_file = to.join(taunus_skills_api::SIG_FILE);
        if std::fs::read_to_string(&sig_file).ok().as_deref() != Some(sig.as_str()) {
            std::fs::write(&sig_file, &sig).map_err(|e| e.to_string())?;
            changed = true;
        }
    }
    for e in std::fs::read_dir(&to).into_iter().flatten().flatten() {
        if !ids.iter().any(|id| *id == e.file_name().to_string_lossy()) {
            std::fs::remove_dir_all(e.path()).map_err(|e| e.to_string())?;
            changed = true;
        }
    }
    Ok(changed)
}

/// What a skill has as a repository of its own, which is no part of the skill.
const REPOSITORY_FILES: [&str; 4] = [".git", ".gitignore", "LICENSE", "README.md"];

fn is_of_repository(name: &std::ffi::OsStr) -> bool {
    REPOSITORY_FILES.iter().any(|f| name == *f)
}

/// `from` into `to` exactly, without the repository's files: what is not there (any more) is removed.
fn copy(from: &Path, to: &Path) -> Result<bool> {
    let mut changed = false;
    for e in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))?.flatten() {
        if is_of_repository(&e.file_name()) {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            changed |= copy(&p, &to.join(e.file_name()))?;
        } else {
            changed |= install(&p, &to.join(e.file_name()), 0o644)?;
        }
    }
    for e in std::fs::read_dir(to).into_iter().flatten().flatten() {
        let name = e.file_name();
        if name != taunus_skills_api::SIG_FILE
            && (is_of_repository(&name) || !from.join(&name).exists()) {
            let p = e.path();
            let _ = if p.is_dir() { std::fs::remove_dir_all(&p) } else { std::fs::remove_file(&p) };
            changed = true;
        }
    }
    Ok(changed)
}

/// ed25519 (deterministic: the same files give the same signature), base64.
fn sign(pem: &Path, message: &[u8]) -> Result<String> {
    let dir = tempfile_dir()?;
    let msg = dir.join("message");
    std::fs::write(&msg, message).map_err(|e| e.to_string())?;
    let out = Command::new("openssl")
        .args(["pkeyutl", "-sign", "-rawin", "-inkey"])
        .arg(pem)
        .arg("-in")
        .arg(&msg)
        .output();
    let _ = std::fs::remove_dir_all(&dir);
    let out = out.map_err(|e| format!("openssl: {e}"))?;
    if !out.status.success() || out.stdout.len() != 64 {
        return Err(format!("signing failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(base64(&out.stdout))
}

/// A new private folder: one that is already there (someone else's, or a link) is not used.
fn tempfile_dir() -> Result<PathBuf> {
    use std::os::unix::fs::DirBuilderExt;
    let nanos = std::time::UNIX_EPOCH.elapsed().map_or(0, |d| d.as_nanos());
    let d = std::env::temp_dir().join(format!("xtask-skill-{}-{nanos}", std::process::id()));
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&d)
        .map_err(|e| format!("{}: {e}", d.display()))?;
    Ok(d)
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { T[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' });
        }
    }
    s
}

#[cfg(test)]
mod tests {
    #[test]
    fn removing_the_staged_skills() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("skills");
        assert_eq!(super::remove_tree(&dir), Ok(false));
        std::fs::write(&dir, "not a directory").unwrap();
        assert!(super::remove_tree(&dir).is_err());
        std::fs::remove_file(&dir).unwrap();
        std::fs::create_dir(&dir).unwrap();
        assert_eq!(super::remove_tree(&dir), Ok(true));
    }

    #[test]
    fn the_signing_folder_is_new_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let (a, b) = (super::tempfile_dir().unwrap(), super::tempfile_dir().unwrap());
        assert_ne!(a, b);
        assert_eq!(std::fs::metadata(&a).unwrap().permissions().mode() & 0o777, 0o700);
        std::fs::remove_dir(a).unwrap();
        std::fs::remove_dir(b).unwrap();
    }

    #[test]
    fn repository_files_are_not_staged() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("from"), d.path().join("to"));
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        for name in ["main.rb", ".git", ".gitignore", "LICENSE", "README.md"] {
            std::fs::write(from.join(name), name).unwrap();
        }
        std::fs::write(to.join("README.md"), "staged by an earlier build").unwrap();
        super::copy(&from, &to).unwrap();
        let staged: Vec<_> =
            std::fs::read_dir(&to).unwrap().map(|e| e.unwrap().file_name()).collect();
        assert_eq!(staged, ["main.rb"]);
    }

    #[test]
    fn base64() {
        assert_eq!(super::base64(b"f"), "Zg==");
        assert_eq!(super::base64(b"fo"), "Zm8=");
        assert_eq!(super::base64(b"foo"), "Zm9v");
        assert_eq!(super::base64(b"foobar"), "Zm9vYmFy");
    }
}
