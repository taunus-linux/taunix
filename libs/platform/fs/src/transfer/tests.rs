use super::*;
use std::os::unix::fs::symlink;

struct Home(tempfile::TempDir, Root);

fn home() -> Home {
    let d = tempfile::tempdir().unwrap();
    let r = Root::new(d.path()).unwrap();
    let p = d.path();
    std::fs::create_dir_all(p.join("src/sub")).unwrap();
    std::fs::create_dir(p.join("dest")).unwrap();
    std::fs::write(p.join("src/a.txt"), "new").unwrap();
    std::fs::write(p.join("src/sub/b"), "bee").unwrap();
    symlink("/etc/passwd", p.join("src/sub/link")).unwrap();
    Home(d, r)
}

impl Home {
    fn p(&self, s: &str) -> PathBuf {
        self.1.path().join(s)
    }
    fn go(&self, from: &str, to: &str, mv: bool, clash: OnClash) -> Result<()> {
        transfer(
            &self.1,
            &[self.p(from)],
            &self.p(to),
            mv,
            clash,
            &AtomicBool::new(false),
            &mut |_| {},
        )
    }
    fn read(&self, s: &str) -> String {
        std::fs::read_to_string(self.p(s)).unwrap()
    }
    /// no hidden leftovers
    fn clean(&self, dir: &str) -> bool {
        std::fs::read_dir(self.p(dir))
            .unwrap()
            .all(|e| !e.unwrap().file_name().to_string_lossy().starts_with('.'))
    }
}

#[test]
fn copies_a_tree_and_links_as_links() {
    let h = home();
    h.go("src", "dest", false, OnClash::Fail).unwrap();
    assert_eq!((h.read("dest/src/a.txt"), h.read("dest/src/sub/b")), ("new".into(), "bee".into()));
    assert_eq!(std::fs::read_link(h.p("dest/src/sub/link")).unwrap(), Path::new("/etc/passwd"));
    assert!(h.p("src/a.txt").exists() && h.clean("dest"));
}

#[test]
fn moves() {
    let h = home();
    h.go("src/sub", "dest", true, OnClash::Fail).unwrap();
    assert!(!h.p("src/sub").exists() && h.read("dest/sub/b") == "bee");
    // into the folder it is in: nothing happens
    h.go("dest/sub", "dest", true, OnClash::Fail).unwrap();
    assert_eq!(h.read("dest/sub/b"), "bee");
}

#[test]
fn never_overwrites_unasked() {
    let h = home();
    std::fs::write(h.p("dest/a.txt"), "old").unwrap();
    let c = clashes(&h.1, &[h.p("src/a.txt")], &h.p("dest")).unwrap();
    assert_eq!(c, [Clash { name: "a.txt".into(), replaceable: true }]);
    for mv in [false, true] {
        assert_eq!(
            h.go("src/a.txt", "dest", mv, OnClash::Fail),
            Err(Error::Exists("a.txt".into()))
        );
        h.go("src/a.txt", "dest", mv, OnClash::Skip).unwrap();
        assert_eq!((h.read("dest/a.txt"), h.read("src/a.txt")), ("old".into(), "new".into()));
    }
    h.go("src/a.txt", "dest", false, OnClash::KeepBoth).unwrap();
    assert_eq!(h.read("dest/a (2).txt"), "new");
    h.go("src/a.txt", "dest", false, OnClash::Replace).unwrap();
    assert!(h.read("dest/a.txt") == "new" && h.clean("dest"));
    // a copy beside itself
    h.go("src/a.txt", "src", false, OnClash::Fail).unwrap();
    assert_eq!(h.read("src/a (2).txt"), "new");
}

#[test]
fn a_folder_is_never_replaced() {
    let h = home();
    std::fs::create_dir(h.p("dest/sub")).unwrap();
    std::fs::write(h.p("dest/sub/mine"), "x").unwrap();
    assert!(!clashes(&h.1, &[h.p("src/sub")], &h.p("dest")).unwrap()[0].replaceable);
    assert_eq!(h.go("src/sub", "dest", false, OnClash::Replace), Err(Error::Exists("sub".into())));
    h.go("src/sub", "dest", false, OnClash::KeepBoth).unwrap();
    assert!(h.p("dest/sub/mine").exists() && h.p("dest/sub (2)/b").exists());
}

#[test]
fn refuses_into_itself_and_outside() {
    let h = home();
    for mv in [false, true] {
        assert_eq!(h.go("src", "src", mv, OnClash::Fail), Err(Error::IntoItself));
        assert_eq!(h.go("src", "src/sub", mv, OnClash::Fail), Err(Error::IntoItself));
    }
    symlink(h.p("src/sub"), h.p("dest/into")).unwrap();
    assert_eq!(h.go("src", "dest/into", false, OnClash::Fail), Err(Error::IntoItself));
    symlink("/tmp", h.p("out")).unwrap();
    assert_eq!(h.go("src", "out", false, OnClash::Fail), Err(Error::Outside));
    assert!(h.0.path().join("src/a.txt").exists());
}

#[test]
fn cancelled_or_failed_leaves_nothing() {
    let h = home();
    let cancel = AtomicBool::new(false);
    let r = transfer(&h.1, &[h.p("src")], &h.p("dest"), false, OnClash::Fail, &cancel, &mut |_| {
        cancel.store(true, Ordering::Relaxed)
    });
    assert_eq!(r, Err(Error::Cancelled));
    assert_eq!(std::fs::read_dir(h.p("dest")).unwrap().count(), 0);
    let pipe = std::ffi::CString::new(h.p("src/pipe").to_str().unwrap()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(pipe.as_ptr(), 0o600) }, 0);
    assert_eq!(h.go("src", "dest", false, OnClash::Fail), Err(Error::Special("pipe".into())));
    assert_eq!(std::fs::read_dir(h.p("dest")).unwrap().count(), 0);
}
