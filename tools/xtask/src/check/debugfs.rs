//! Reading a built image without mounting it.
use std::path::{Path, PathBuf};
use std::process::Command;

/// An ext4 image file, read with debugfs.
pub struct Image(pub PathBuf);

impl Image {
    /// debugfs says nothing useful in its exit status: its output counts
    pub fn ask(&self, request: &str) -> String {
        let o = Command::new("debugfs").arg("-R").arg(request).arg(&self.0).output();
        o.map_or_else(|_| String::new(), |o| String::from_utf8_lossy(&o.stdout).into_owned())
    }

    pub fn has(&self, path: &str) -> bool {
        self.ask(&format!("stat {path}")).lines().any(|l| l.starts_with("Inode:"))
    }

    pub fn dump(&self, path: &str, to: &Path) -> Vec<u8> {
        let _ = std::fs::remove_file(to);
        self.ask(&format!("dump {path} {}", to.display()));
        std::fs::read(to).unwrap_or_default()
    }
}

/// "Mode:  0755": everything for the owner, read and execute for others
pub fn executable(stat: &str) -> bool {
    let Some(mode) = stat.split("Mode:").nth(1).and_then(|s| s.split_whitespace().next()) else {
        return false;
    };
    let d: Vec<char> = mode.trim_start_matches('0').chars().collect();
    d.len() == 3 && d[0] == '7' && d[2] == '5'
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modes() {
        let stat = |m: &str| format!("Inode: 12   Type: regular    Mode:  {m}   Flags: 0x80000");
        assert!(executable(&stat("0755")) && executable(&stat("0775")));
        assert!(
            !executable(&stat("0644"))
                && !executable(&stat("0700"))
                && !executable("File not found")
        );
    }
}
