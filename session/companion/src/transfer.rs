//! File transfers (docs/COMPANION.md 1.8): linkd passes one phone connection through to a stream of
//! ours. An upload collects in a hidden part file next to its target and resumes from it; the file
//! appears under its name only when all of it arrived and its checksum is right.
use sha2::{Digest, Sha256};
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use taunus_companion_proto::transfer::{Accept, Conflict, Done, Get, Header, Put, Reply};
use taunus_companion_proto::{Code, Error};
use taunus_fs::Root;

const PART: &str = ".taunus-part-";
/// Left free after an upload: the device needs some.
const SPARE: u64 = 64 << 20;
/// Part files nobody came back for.
const STALE: Duration = Duration::from_secs(7 * 24 * 3600);

fn io(e: std::io::Error) -> Error {
    Error::failed(e.to_string())
}

fn say(s: &mut impl Write, r: Reply) -> Result<(), Error> {
    s.write_all(r.to_line().as_bytes()).map_err(io)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn checksum(f: &mut File) -> Result<String, Error> {
    f.seek(SeekFrom::Start(0)).map_err(io)?;
    let mut sum = Sha256::new();
    std::io::copy(f, &mut sum).map_err(io)?;
    Ok(hex(&sum.finalize()))
}

/// The folder to write to, made if missing, as its real path.
fn folder(root: &Root, dir: &str) -> Result<PathBuf, Error> {
    let wanted = crate::files::below(root, dir)?;
    let mut at = root.path().to_path_buf();
    for part in wanted.strip_prefix(root.path()).unwrap_or(Path::new("")).components() {
        let next = at.join(part);
        if next.symlink_metadata().is_err() {
            let name = part.as_os_str().to_str().ok_or_else(|| Error::invalid("bad name"))?;
            taunus_fs::mkdir(root, &at, name).map_err(crate::files::error)?;
        }
        at = root.dir(&next).map_err(crate::files::error)?;
    }
    Ok(at)
}

/// "photo (2).jpg"
fn free_name(dir: &Path, name: &str) -> Result<PathBuf, Error> {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => name.split_at(i),
        _ => (name, ""),
    };
    (2..1000)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| p.symlink_metadata().is_err())
        .ok_or_else(|| Error::new(Code::Exists, "too many files of that name"))
}

/// Remove a part file; one that stays is taken up again by the next upload, so say why.
fn discard(part: &Path) {
    if let Err(e) = std::fs::remove_file(part) {
        eprintln!("taunus-companiond: cannot remove {}: {e}", part.display());
    }
}

fn sweep(dir: &Path) {
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| SystemTime::now().duration_since(t).is_ok_and(|a| a > STALE));
        if old && e.file_name().to_string_lossy().starts_with(PART) {
            discard(&e.path());
        }
    }
}

fn relative(root: &Root, p: &Path) -> String {
    p.strip_prefix(root.path()).unwrap_or(p).to_string_lossy().into_owned()
}

/// The announced checksum, lower case, if it and the file name can be used.
fn checked(p: &Put) -> Result<String, Error> {
    let sum = p.sha256.to_ascii_lowercase();
    if sum.len() != 64 || !sum.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(Error::invalid("sha256"));
    }
    if p.name.trim().is_empty()
        || p.name.starts_with('.')
        || p.name.contains(['/', '\0'])
        || p.name.len() > 255
    {
        return Err(Error::invalid("that name cannot be used"));
    }
    Ok(sum)
}

/// The locked part file of this upload and how much of it is there.
fn open_part(dir: &Path, p: &Put, sum: &str) -> Result<(PathBuf, File, u64), Error> {
    // the same upload again finds the same part file
    let id = hex(&Sha256::digest(format!("{}\0{}\0{sum}", p.name, p.size)));
    let part = dir.join(format!("{PART}{}", &id[..24]));
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, libc::O_NOFOLLOW);
    let file = options.open(&part).map_err(io)?;
    // SAFETY: flock only takes the descriptor, which `file` keeps open
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return Err(Error::busy());
    }
    let mut have = file.metadata().map_err(io)?.len();
    if have > p.size {
        file.set_len(0).map_err(io)?;
        have = 0;
    }
    Ok((part, file, have))
}

fn put(root: &Root, s: &mut (impl Read + Write), p: Put) -> Result<(), Error> {
    let sum = checked(&p)?;
    let dir = folder(root, &p.dir)?;
    sweep(&dir);
    let mut target = dir.join(&p.name);
    if target.symlink_metadata().is_ok() {
        match p.conflict {
            Conflict::Ask => {
                return Err(Error::new(Code::Exists, format!("{} is there already", p.name)))
            }
            Conflict::Skip => {
                return say(s, Reply::Done(Done { path: relative(root, &target), skipped: true }))
            }
            Conflict::KeepBoth => target = free_name(&dir, &p.name)?,
            Conflict::Replace if target.is_dir() => {
                return Err(Error::new(Code::Exists, "a folder has that name"))
            }
            Conflict::Replace => {}
        }
    }
    let (part, mut file, have) = open_part(&dir, &p, &sum)?;
    if crate::system::free_space(&dir)
        .is_some_and(|free| free < (p.size - have).saturating_add(SPARE))
    {
        return Err(Error::failed("not enough space on the device"));
    }
    say(s, Reply::Ok(Accept::Put { offset: have }))?;
    file.seek(SeekFrom::Start(have)).map_err(io)?;
    let got = std::io::copy(&mut Read::by_ref(s).take(p.size - have), &mut file).map_err(io)?;
    if got != p.size - have {
        // the connection dropped: what is there stays for next time
        return Err(Error::failed("the upload stopped"));
    }
    if checksum(&mut file)? != sum {
        discard(&part);
        return Err(Error::failed("the file arrived damaged"));
    }
    file.sync_all().map_err(io)?;
    // the name may have been taken meanwhile
    if p.conflict != Conflict::Replace && target.symlink_metadata().is_ok() {
        target = free_name(&dir, &p.name)?;
    }
    std::fs::rename(&part, &target).map_err(io)?;
    say(s, Reply::Done(Done { path: relative(root, &target), skipped: false }))
}

fn get(root: &Root, s: &mut impl Write, g: Get) -> Result<(), Error> {
    let path = crate::files::readable(root, &g.path)?;
    let mut options = OpenOptions::new();
    options.read(true);
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        libc::O_NOFOLLOW | libc::O_NONBLOCK,
    );
    let mut file = options.open(&path).map_err(io)?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() || g.offset > meta.len() {
        return Err(Error::invalid("not a file, or past its end"));
    }
    let sha256 = checksum(&mut file)?;
    say(s, Reply::Ok(Accept::Get { size: meta.len(), sha256 }))?;
    file.seek(SeekFrom::Start(g.offset)).map_err(io)?;
    std::io::copy(&mut file.take(meta.len() - g.offset), s).map_err(io)?;
    Ok(())
}

/// Serve one transfer on `s` below `root`.
pub fn serve(root: &Root, s: &mut (impl Read + Write), header: Header) {
    let result = match header {
        Header::Put(p) => put(root, s, p),
        Header::Get(g) => get(root, s, g),
    };
    if let Err(e) = result {
        // fails only when the phone is gone, and then there is nobody to tell
        let _ = say(s, Reply::Err(e));
    }
}

/// linkd asks us to take the transfer of connection `conn`.
pub fn start(conn: u64, header: Header) {
    std::thread::spawn(move || {
        match (taunus_companion_ipc::transfer(crate::socket(), conn), crate::files::root()) {
            (Ok(mut s), Ok(root)) => serve(&root, &mut s, header),
            (Err(e), _) => eprintln!("taunus-companiond: transfer: {e}"),
            (_, Err(e)) => eprintln!("taunus-companiond: transfer: {}", e.text),
        }
    });
}

#[cfg(test)]
mod tests;
