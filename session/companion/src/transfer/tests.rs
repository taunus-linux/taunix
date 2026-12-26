use super::*;
use std::os::unix::net::UnixStream;

fn run(root: &Root, header: Header, send: &[u8]) -> (Vec<Reply>, Vec<u8>) {
    let (mut phone, mut device) = UnixStream::pair().unwrap();
    let root = root.clone();
    let server = std::thread::spawn(move || serve(&root, &mut device, header));
    let _ = phone.write_all(send);
    let _ = phone.shutdown(std::net::Shutdown::Write);
    let mut all = Vec::new();
    // a refusal leaves what was sent unread, which ends the stream with a reset
    let _ = phone.read_to_end(&mut all);
    server.join().unwrap();
    // reply lines; after a get's `ok` the rest is the file
    let mut replies = Vec::new();
    let mut at = 0;
    while let Some(end) = all[at..].iter().position(|&b| b == b'\n') {
        let Some(r) = std::str::from_utf8(&all[at..at + end]).ok().and_then(Reply::parse) else {
            break;
        };
        at += end + 1;
        let data = matches!(r, Reply::Ok(Accept::Get { .. }));
        replies.push(r);
        if data {
            break;
        }
    }
    (replies, all[at..].to_vec())
}

fn upload(data: &[u8], name: &str, conflict: Conflict) -> Header {
    let sha256 = hex(&Sha256::digest(data));
    Header::Put(Put {
        dir: "Downloads/new".into(),
        name: name.into(),
        size: data.len() as u64,
        sha256,
        conflict,
    })
}

fn done(path: &str, skipped: bool) -> Reply {
    Reply::Done(Done { path: path.into(), skipped })
}

#[test]
fn an_upload_resumes_after_a_dropped_connection() {
    let d = tempfile::tempdir().unwrap();
    let root = Root::new(d.path()).unwrap();
    let data: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    let (first, _) = run(&root, upload(&data, "a.bin", Conflict::Ask), &data[..70_000]);
    assert_eq!(first[0], Reply::Ok(Accept::Put { offset: 0 }));
    assert!(matches!(first[1], Reply::Err(_)));
    assert!(!d.path().join("Downloads/new/a.bin").exists());
    let (second, _) = run(&root, upload(&data, "a.bin", Conflict::Ask), &data[70_000..]);
    assert_eq!(
        second,
        [Reply::Ok(Accept::Put { offset: 70_000 }), done("Downloads/new/a.bin", false)]
    );
    assert_eq!(std::fs::read(d.path().join("Downloads/new/a.bin")).unwrap(), data);
    // no part file is left
    assert_eq!(std::fs::read_dir(d.path().join("Downloads/new")).unwrap().count(), 1);
}

#[test]
fn clashes_damage_and_names() {
    let d = tempfile::tempdir().unwrap();
    let root = Root::new(d.path()).unwrap();
    run(&root, upload(b"one", "a.txt", Conflict::Ask), b"one");
    let (ask, _) = run(&root, upload(b"two", "a.txt", Conflict::Ask), b"");
    assert!(matches!(&ask[0], Reply::Err(e) if e.code == Code::Exists));
    let (skip, _) = run(&root, upload(b"two", "a.txt", Conflict::Skip), b"");
    assert_eq!(skip, [done("Downloads/new/a.txt", true)]);
    let (both, _) = run(&root, upload(b"two", "a.txt", Conflict::KeepBoth), b"two");
    assert_eq!(both[1], done("Downloads/new/a (2).txt", false));
    run(&root, upload(b"three", "a.txt", Conflict::Replace), b"three");
    assert_eq!(std::fs::read(d.path().join("Downloads/new/a.txt")).unwrap(), b"three");
    // not what was announced
    let (bad, _) = run(&root, upload(b"abc", "b.txt", Conflict::Ask), b"xyz");
    assert!(matches!(bad[1], Reply::Err(_)));
    assert!(!d.path().join("Downloads/new/b.txt").exists());
    for name in [".profile", "../x", "a/b", ""] {
        let (r, _) = run(&root, upload(b"x", name, Conflict::Replace), b"x");
        assert!(matches!(r[0], Reply::Err(_)), "{name:?}");
    }
}

#[test]
fn downloads_from_an_offset_and_stays_home() {
    let d = tempfile::tempdir().unwrap();
    let out = tempfile::tempdir().unwrap();
    let root = Root::new(d.path()).unwrap();
    std::fs::write(d.path().join("f"), b"0123456789").unwrap();
    std::fs::write(out.path().join("secret"), b"x").unwrap();
    std::os::unix::fs::symlink(out.path().join("secret"), d.path().join("link")).unwrap();
    std::os::unix::fs::symlink(out.path(), d.path().join("away")).unwrap();
    let (r, bytes) = run(&root, Header::Get(Get { path: "f".into(), offset: 4 }), b"");
    assert_eq!(
        r,
        [Reply::Ok(Accept::Get { size: 10, sha256: hex(&Sha256::digest(b"0123456789")) })]
    );
    assert_eq!(bytes, b"456789");
    for path in ["link", "away/secret", "../f", ".bashrc"] {
        let (r, bytes) = run(&root, Header::Get(Get { path: path.into(), offset: 0 }), b"");
        assert!(matches!(r[0], Reply::Err(_)) && bytes.is_empty(), "{path}");
    }
    let (r, _) = run(
        &root,
        Header::Put(Put {
            dir: "away".into(),
            name: "x".into(),
            size: 1,
            sha256: hex(&Sha256::digest(b"x")),
            conflict: Conflict::Ask,
        }),
        b"x",
    );
    assert!(matches!(r[0], Reply::Err(_)));
    assert!(!out.path().join("x").exists());
}
