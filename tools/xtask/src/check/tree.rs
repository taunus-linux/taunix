//! Walks over directory trees on the build machine.
use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Every setuid or setgid file below `root`, as a path on the device; a directory that cannot be
/// read is listed too.
pub fn setuid(dir: &Path, root: &Path, out: &mut Vec<String>) {
    let name = |p: &Path| format!("/{}", p.strip_prefix(root).unwrap_or(p).display());
    let Ok(entries) = std::fs::read_dir(dir) else {
        out.push(format!("{} (unreadable)", name(dir)));
        return;
    };
    for e in entries.flatten() {
        match e.metadata() {
            Ok(m) if m.is_dir() => setuid(&e.path(), root, out),
            Ok(m) if m.is_file() && m.mode() & 0o6000 != 0 => out.push(name(&e.path())),
            _ => {}
        }
    }
}

/// Every file below `dir`, relative to it.
pub fn files(dir: &Path, below: &Path, out: &mut Vec<String>) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => files(&e.path(), below, out),
            Ok(t) if t.is_file() => out.extend(
                e.path().strip_prefix(below).ok().map(|p| p.to_string_lossy().into_owned()),
            ),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_setuid_files() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        std::fs::create_dir_all(d.join("usr/bin")).unwrap();
        for (f, mode) in [("usr/bin/su", 0o4755), ("usr/bin/wall", 0o2755), ("usr/bin/ls", 0o755)] {
            std::fs::write(d.join(f), "").unwrap();
            std::fs::set_permissions(d.join(f), std::fs::Permissions::from_mode(mode)).unwrap();
        }
        let mut found = Vec::new();
        setuid(d, d, &mut found);
        found.sort();
        assert_eq!(found, ["/usr/bin/su", "/usr/bin/wall"]);
    }
}
