//! Local trees onto the running device, only what differs. Same type, mode, size and modification
//! time = the same file (rsync's rule; tar carries the time over), so the device only has to
//! `stat`. Links are always sent.
use crate::device::root;
use crate::run::Result;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
enum Kind {
    Dir,
    File { size: u64, mtime: i64 },
    Link,
}

#[derive(Clone, Debug)]
struct Entry {
    /// the tree it comes from
    from: PathBuf,
    kind: Kind,
    mode: u32,
}

/// What the trees hold together, by path below them: a later tree's entry wins (the device
/// overlay). `plain`: modes as for data (`u=rwX,go=rX`), whatever the checkout has.
fn collect(trees: &[PathBuf], plain: bool) -> Result<BTreeMap<String, Entry>> {
    fn walk(
        tree: &Path,
        below: &str,
        plain: bool,
        all: &mut BTreeMap<String, Entry>,
    ) -> Result<()> {
        let dir = tree.join(below);
        let fail = |e: std::io::Error| format!("{}: {e}", dir.display());
        for e in std::fs::read_dir(&dir).map_err(fail)? {
            let e = e.map_err(fail)?;
            let name = e.file_name().to_string_lossy().into_owned();
            if name == "__pycache__" || name == ".gitignore" {
                continue;
            }
            let rel = if below.is_empty() { name } else { format!("{below}/{name}") };
            let m = e.metadata().map_err(fail)?;
            let kind = if m.is_symlink() {
                Kind::Link
            } else if m.is_dir() {
                Kind::Dir
            } else {
                Kind::File { size: m.len(), mtime: m.mtime() }
            };
            let mut mode = m.permissions().mode() & 0o7777;
            if plain {
                mode = if kind == Kind::Dir || mode & 0o111 != 0 { 0o755 } else { 0o644 };
            }
            all.insert(rel.clone(), Entry { from: tree.to_path_buf(), kind: kind.clone(), mode });
            if kind == Kind::Dir {
                walk(tree, &rel, plain, all)?;
            }
        }
        Ok(())
    }
    let mut all = BTreeMap::new();
    for t in trees {
        walk(t, "", plain, &mut all)?;
    }
    Ok(all)
}

/// The paths to send. `there`: the device's `stat -c '%a|%F|%s|%Y|%n'`, one line per path it has.
fn differing<'a>(all: &'a BTreeMap<String, Entry>, there: &str) -> Vec<(&'a String, &'a Entry)> {
    let have: HashMap<&str, (u32, &str, u64, i64)> = there
        .lines()
        .filter_map(|l| {
            let mut f = l.splitn(5, '|');
            let mode = u32::from_str_radix(f.next()?, 8).ok()?;
            let (kind, size, mtime) = (f.next()?, f.next()?.parse().ok()?, f.next()?.parse().ok()?);
            Some((f.next()?, (mode, kind, size, mtime)))
        })
        .collect();
    all.iter()
        .filter(|(path, e)| {
            let Some(&(mode, kind, size, mtime)) = have.get(path.as_str()) else { return true };
            match e.kind {
                Kind::Link => true,
                Kind::Dir => kind != "directory" || mode != e.mode,
                Kind::File { size: s, mtime: t } => {
                    !kind.starts_with("regular") || (mode, size, mtime) != (e.mode, s, t)
                }
            }
        })
        .collect()
}

fn ask(to: &str, paths: &[&String]) -> Result<String> {
    // the list on standard input: too long for a command line
    let line = format!(
        "mkdir -p '{to}' && cd '{to}' && tr '\\n' '\\0' | \
         xargs -0 stat -c '%a|%F|%s|%Y|%n' 2>/dev/null; true"
    );
    let mut child = root()
        .args(["shell", &line])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| format!("tdt: {e}"))?;
    let list: String = paths.iter().map(|p| format!("{p}\n")).collect();
    let mut input = child.stdin.take().ok_or("tdt: no input")?;
    // written beside the reading: the answer may be longer than the pipe holds
    let writer = std::thread::spawn(move || input.write_all(list.as_bytes()));
    let out = child.wait_with_output().map_err(|e| format!("tdt: {e}"))?;
    writer.join().map_err(|_| "tdt: writing failed")?.map_err(|e| format!("tdt: {e}"))?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
        .ok_or_else(|| "asking the device for its files failed".into())
}

/// Bring `to` on the device up to date with `trees` (files only added or replaced). `progress` gets
/// the share sent so far (0 to 1). Returns the paths sent.
pub fn send(
    trees: &[PathBuf],
    to: &str,
    plain: bool,
    progress: &mut dyn FnMut(f32),
) -> Result<Vec<String>> {
    let all = collect(trees, plain)?;
    let there = ask(to, &all.keys().collect::<Vec<_>>())?;
    let new = differing(&all, &there);
    let files: Vec<_> = new.iter().filter(|(_, e)| matches!(e.kind, Kind::File { .. })).collect();
    let bytes: u64 = files
        .iter()
        .map(|(_, e)| if let Kind::File { size, .. } = e.kind { size } else { 0 })
        .sum();
    println!(
        "{to}: {} of {} entries differ, {} KiB of files",
        new.len(),
        all.len(),
        bytes.div_ceil(1024)
    );
    if new.is_empty() {
        return Ok(Vec::new());
    }
    let mut tar = Command::new("tar");
    tar.args(["--owner=0", "--group=0", "--numeric-owner", "--no-recursion", "-c"]);
    if plain {
        tar.arg("--mode=u=rwX,go=rX");
    }
    let mut from = None;
    for (path, e) in &new {
        if from != Some(&e.from) {
            tar.arg("-C").arg(&e.from);
            from = Some(&e.from);
        }
        tar.arg(format!("./{path}"));
    }
    let mut tar = tar.stdout(Stdio::piped()).spawn().map_err(|e| format!("tar: {e}"))?;
    let mut pipe = tar.stdout.take().ok_or("tar: no output")?;
    let mut unpack = root()
        .args(["shell", &format!("tar -x -o -C '{to}'")])
        .stdin(Stdio::piped())
        .spawn()
        .map_err(|e| format!("tdt: {e}"))?;
    let sent = unpack
        .stdin
        .take()
        .ok_or("tdt: no input".to_string())
        .and_then(|mut input| copy(&mut pipe, &mut input, bytes, progress));
    let unpacked = unpack.wait().map_err(|e| format!("tdt: {e}"))?;
    // a tar left writing ends with the pipe
    drop(pipe);
    let packed = tar.wait().map_err(|e| format!("tar: {e}"))?;
    sent?;
    if !unpacked.success() {
        return Err("unpacking on the device failed".into());
    }
    packed
        .success()
        .then(|| new.iter().map(|(p, _)| p.to_string()).collect())
        .ok_or_else(|| "tar failed".into())
}

/// `total`: roughly what comes (the files; tar adds a little). Reports at most 20 steps, each costs
/// a moment.
fn copy(
    from: &mut impl Read,
    to: &mut impl Write,
    total: u64,
    progress: &mut dyn FnMut(f32),
) -> Result<()> {
    let mut buf = vec![0u8; 256 * 1024];
    let (mut done, mut told) = (0u64, 0u64);
    loop {
        let n = from.read(&mut buf).map_err(|e| format!("tar: {e}"))?;
        if n == 0 {
            return Ok(());
        }
        to.write_all(&buf[..n]).map_err(|e| format!("to the device: {e}"))?;
        done += n as u64;
        let step = (done * 20 / total.max(1)).min(20);
        if step > told {
            told = step;
            progress(step as f32 / 20.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn later_trees_win_and_only_differences_go() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("a"), d.path().join("b"));
        for (t, text) in [(&a, "base"), (&b, "overlay")] {
            std::fs::create_dir_all(t.join("etc")).unwrap();
            std::fs::write(t.join("etc/x"), text).unwrap();
        }
        std::os::unix::fs::symlink("x", a.join("etc/l")).unwrap();
        let all = collect(&[a, b.clone()], true).unwrap();
        assert_eq!(all["etc/x"].from, b);
        let Kind::File { size, mtime } = all["etc/x"].kind else { panic!("not a file") };
        let paths = |there: &str| {
            differing(&all, there).iter().map(|(p, _)| p.as_str()).collect::<Vec<_>>()
        };
        assert_eq!(paths(""), ["etc", "etc/l", "etc/x"]);
        let same = format!(
            "755|directory|40|1|etc\n777|symbolic link|1|1|etc/l\n\
             644|regular file|{size}|{mtime}|etc/x\n"
        );
        assert_eq!(paths(&same), ["etc/l"]);
        assert_eq!(paths(&same.replace("644|", "600|")), ["etc/l", "etc/x"]);
        assert_eq!(paths(&same.replace(&format!("|{mtime}|"), "|0|")), ["etc/l", "etc/x"]);
    }
}
