//! Where things are, and the settings of build.conf. Its values include secrets: never print them.
use crate::run::Result;
use std::path::{Path, PathBuf};

pub struct Config {
    /// the repository
    pub root: PathBuf,
    /// big outputs, outside the repository (where the link `work` points)
    pub base: PathBuf,
    pub out: PathBuf,
    pub debug: bool,
    pub device: String,
    pub devdir: PathBuf,
    /// the device this one extends (devices/<id>/extends): its overlay, packages and boot files
    /// apply first
    pub parent: Option<PathBuf>,
    /// (client id, secret); None: built without Google sign-in
    pub google: Option<(String, String)>,
    pub conf_file: PathBuf,
}

/// The value of KEY=value: the last one wins, surrounding quotes go. Empty when there is none.
pub fn value(text: &str, key: &str) -> String {
    let v = text
        .lines()
        .filter_map(|l| l.trim_start().strip_prefix(key)?.trim_start().strip_prefix('='))
        .next_back()
        .map_or("", str::trim);
    v.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(v).to_string()
}

/// packages.txt for a build type: `#` comments; a line tagged @debug / @release only goes into
/// that one (build-rootfs.sh reads it the same way).
pub fn packages(text: &str, build_type: &str) -> Vec<String> {
    let mut all = Vec::new();
    for line in text.lines() {
        let words: Vec<&str> = line.split('#').next().unwrap_or("").split_whitespace().collect();
        if words.iter().any(|w| matches!(*w, "@debug" | "@release") && &w[1..] != build_type) {
            continue;
        }
        all.extend(
            words.iter().filter(|w| !matches!(**w, "@debug" | "@release")).map(|w| w.to_string()),
        );
    }
    all
}

fn env_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The contents of a file that may be missing; one that is there but unreadable is an error.
fn read_optional(path: &Path) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// The folder of the device `devdir` extends, if it says so.
fn parent_of(root: &Path, devdir: &Path) -> Result<Option<PathBuf>> {
    let Some(id) = read_optional(&devdir.join("extends"))? else { return Ok(None) };
    let dir = root.join("devices").join(id.trim());
    if !dir.join("device.toml").is_file() {
        return Err(format!("{}/extends: there is no device {}", devdir.display(), id.trim()));
    }
    Ok(Some(dir))
}

fn google_client(text: &str, conf: &Path) -> Result<Option<(String, String)>> {
    match (value(text, "GOOGLE_CLIENT_ID"), value(text, "GOOGLE_CLIENT_SECRET")) {
        (id, secret) if !id.is_empty() && !secret.is_empty() => Ok(Some((id, secret))),
        (id, secret) if id.is_empty() && secret.is_empty() => Ok(None),
        _ => Err(format!(
            "{}: set both GOOGLE_CLIENT_ID and GOOGLE_CLIENT_SECRET, or neither",
            conf.display()
        )),
    }
}

impl Config {
    pub fn load() -> Result<Config> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .ok_or("no repository root")?
            .to_path_buf();
        let work = root.join("work");
        let base = std::fs::canonicalize(&work)
            .map_err(|e| format!("{} (link to the build directory): {e}", work.display()))?;
        let conf_file = env_path("TAUNUS_BUILD_CONF").unwrap_or_else(|| root.join("build.conf"));
        let text = read_optional(&conf_file)?.unwrap_or_default();
        let conf = conf_file.display();
        let debug = match value(&text, "BUILD_TYPE").as_str() {
            "" | "release" => false,
            "debug" => true,
            other => {
                return Err(format!("{conf}: BUILD_TYPE must be release or debug, not '{other}'"))
            }
        };
        let device = Some(value(&text, "DEVICE"))
            .filter(|d| !d.is_empty())
            .unwrap_or_else(|| "athena".into());
        let devdir = root.join("devices").join(&device);
        if !devdir.join("device.toml").is_file() {
            return Err(format!(
                "{conf}: DEVICE={device}, but there is no {}/device.toml",
                devdir.display()
            ));
        }
        let parent = parent_of(&root, &devdir)?;
        let google = google_client(&text, &conf_file)?;
        let out = base.join("out");
        std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
        Ok(Config { root, base, out, debug, device, devdir, parent, google, conf_file })
    }

    pub fn build_type(&self) -> &'static str {
        if self.debug {
            "debug"
        } else {
            "release"
        }
    }

    /// out/rootfs[-<device>][-debug].<ext>: athena (the first device) keeps the plain name, any
    /// other device has its own files, so building for one never replaces the image of another
    pub fn rootfs(&self, ext: &str) -> PathBuf {
        let device =
            if self.device == "athena" { String::new() } else { format!("-{}", self.device) };
        self.out.join(format!("rootfs{device}{}.{ext}", if self.debug { "-debug" } else { "" }))
    }

    /// The device folders that make the image, the one it extends first.
    pub fn device_dirs(&self) -> Vec<&Path> {
        self.parent.iter().chain(std::iter::once(&self.devdir)).map(PathBuf::as_path).collect()
    }

    /// image/packages.txt and the packages.txt of the device folders.
    pub fn packages(&self) -> Result<Vec<String>> {
        let mut all = Vec::new();
        let files = std::iter::once(self.root.join("image/packages.txt"))
            .chain(self.device_dirs().into_iter().map(|d| d.join("packages.txt")));
        for p in files {
            match read_optional(&p)? {
                Some(text) => all.extend(packages(&text, self.build_type())),
                None if p.ends_with("image/packages.txt") => {
                    return Err(format!("{}: missing", p.display()))
                }
                None => {}
            }
        }
        Ok(all)
    }

    /// What the build puts into the image beside image/rootfs: programs and downloads.
    pub fn stage(&self, path: &str) -> PathBuf {
        self.base.join("stage").join(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_values() {
        let t = "# BUILD_TYPE=x\nBUILD_TYPE = release \n  BUILD_TYPE=\"debug\"\nBUILD_TYPES=no\n";
        assert_eq!(value(t, "BUILD_TYPE"), "debug");
        assert_eq!(value(t, "DEVICE"), "");
    }

    #[test]
    fn tagged_packages() {
        let t = "a b # c\nsshd @debug\nbase @release\n\nd";
        assert_eq!(packages(t, "debug"), ["a", "b", "sshd", "d"]);
        assert_eq!(packages(t, "release"), ["a", "b", "base", "d"]);
    }

    #[test]
    fn only_a_missing_file_is_optional() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(read_optional(&d.path().join("none")).unwrap(), None);
        // a directory is there, but cannot be read as a file
        assert!(read_optional(d.path()).is_err());
    }
}
