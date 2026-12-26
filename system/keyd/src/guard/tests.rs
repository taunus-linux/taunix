use super::*;

fn guard(debug: bool) -> (tempfile::TempDir, Guard) {
    let d = tempfile::tempdir().unwrap();
    let g = Guard::new(d.path().join("authd"), d.path().join("run-rootdebug"), debug);
    std::fs::create_dir_all(&g.dir).unwrap();
    (d, g)
}

fn key(b: u8) -> String {
    hex::encode([b; 32])
}

fn mode(p: &std::path::Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

#[test]
fn passcode_first_set_then_only_with_the_old_one() {
    let (_d, g) = guard(false);
    assert!(!g.has_passcode());
    assert_eq!(g.check("123456", 100), Err(Refusal::NoPasscode));
    // first time: no old code needed
    g.set_passcode(None, Some("123456"), 100).unwrap();
    assert!(g.has_passcode());
    assert_eq!(mode(&passcode::file(&g.dir)), 0o600);
    // change: without or with a wrong old code refused, with the right one done
    assert_eq!(g.set_passcode(None, Some("654321"), 100), Err(Refusal::Wrong));
    assert_eq!(g.set_passcode(Some("111111"), Some("654321"), 100), Err(Refusal::Wrong));
    g.set_passcode(Some("123456"), Some("654321"), 100).unwrap();
    assert!(g.check("654321", 100).is_ok());
    assert_eq!(g.check("123456", 100), Err(Refusal::Wrong));
    // bad new codes are refused before anything is checked
    assert!(matches!(g.set_passcode(Some("654321"), Some("12a4"), 100), Err(Refusal::Other(_))));
    assert!(matches!(g.set_passcode(Some("654321"), Some("123"), 100), Err(Refusal::Other(_))));
    // remove (with the code), then a first set is possible again
    g.set_passcode(Some("654321"), None, 100).unwrap();
    assert!(!g.has_passcode());
    g.set_passcode(None, Some("2580"), 100).unwrap();
}

#[test]
fn setting_the_clock_forward_does_not_end_a_delay() {
    thread_local!(static BOOT: Cell<u64> = const { Cell::new(50) });
    let (_d, mut g) = guard(false);
    g.clock = || BOOT.get();
    g.set_passcode(None, Some("123456"), 0).unwrap();
    for _ in 0..5 {
        let _ = g.check("000000", 1000);
    }
    assert_eq!(g.check("123456", 1_000_000), Err(Refusal::Wait(30)));
    BOOT.set(70);
    assert_eq!(g.wait(1_000_000), 10);
    BOOT.set(80);
    assert!(g.check("123456", 1_000_000).is_ok());
}

#[test]
fn delays_grow_and_survive_a_restart() {
    assert_eq!((0..5).map(delay).collect::<Vec<_>>(), vec![0; 5]);
    assert_eq!((delay(5), delay(6), delay(7), delay(40)), (30, 60, 120, MAX_DELAY));
    let (_d, g) = guard(false);
    g.set_passcode(None, Some("123456"), 0).unwrap();
    for _ in 0..4 {
        assert_eq!(g.check("000000", 1000), Err(Refusal::Wrong));
    }
    assert_eq!(g.wait(1000), 0);
    // the fifth: the delay starts and is the answer
    assert_eq!(g.check("000000", 1000), Err(Refusal::Wait(30)));
    // the right code is not even checked while the delay runs, also by a new instance (service
    // restart)
    let g2 = Guard::new(g.dir.clone(), g.run.clone(), false);
    assert_eq!(g2.check("123456", 1010), Err(Refusal::Wait(20)));
    assert_eq!(g2.check("000000", 1030), Err(Refusal::Wait(60)));
    assert_eq!(g2.wait(1030), 60);
    // a clock set back does not make it longer than the longest delay
    g2.set_fails(6, 1090 + 10 * MAX_DELAY).unwrap();
    assert_eq!(g2.wait(1090), MAX_DELAY);
    let g2 = Guard::new(g.dir.clone(), g.run.clone(), false);
    g2.set_fails(6, 1090).unwrap();
    // the right code ends it
    assert!(g2.check("123456", 1090).is_ok());
    assert_eq!(g2.wait(1090), 0);
    assert_eq!(g2.fails(), (0, 0));
    assert_eq!(g2.check("000000", 1090), Err(Refusal::Wrong));
    assert_eq!(g2.wait(1090), 0);
}

#[test]
fn counting_survives_a_file_that_cannot_be_written() {
    let (_d, g) = guard(false);
    g.set_passcode(None, Some("123456"), 0).unwrap();
    g.start();
    let size = std::fs::metadata(g.dir.join("fails")).unwrap().len();
    // the file cannot be written (a directory in its place): no code is checked at all
    std::fs::remove_file(g.dir.join("fails")).unwrap();
    std::fs::create_dir(g.dir.join("fails")).unwrap();
    assert!(matches!(g.check("123456", 100), Err(Refusal::Other(_))));
    std::fs::remove_dir(g.dir.join("fails")).unwrap();
    // what was counted in memory still counts (the refused try was one)
    for _ in 0..3 {
        assert_eq!(g.check("000000", 100), Err(Refusal::Wrong));
    }
    std::fs::remove_file(g.dir.join("fails")).unwrap();
    assert_eq!(g.check("000000", 100), Err(Refusal::Wait(30)));
    assert_eq!(std::fs::metadata(g.dir.join("fails")).unwrap().len(), size);
}

#[test]
fn the_old_passcode_is_imported_once() {
    let (d, g) = guard(false);
    // the user's old copy is taken over once
    let user = d.path().join("user");
    std::fs::create_dir_all(&user).unwrap();
    passcode::set_in(&user, Some("2580")).unwrap();
    g.import(&user);
    assert!(g.check("2580", 0).is_ok());
    g.set_passcode(Some("2580"), None, 0).unwrap();
    g.import(&user);
    assert!(!g.has_passcode());
}

#[test]
fn release_one_computer_passcode_expiry_nothing_kept() {
    let (_d, g) = guard(false);
    let (k1, k2) = (key(1), key(2));
    assert_eq!(g.on(None, std::slice::from_ref(&k1), 100, 100), Err(Refusal::NoPasscode));
    g.set_passcode(None, Some("1234"), 100).unwrap();
    assert_eq!(g.on(Some("1234"), std::slice::from_ref(&k1), 100, 100), Err(Refusal::Short));
    g.set_passcode(Some("1234"), Some("123456"), 100).unwrap();
    assert!(matches!(
        g.on(Some("123456"), &[k1.clone(), k2.clone()], 100, 100),
        Err(Refusal::Other(_))
    ));
    assert!(matches!(g.on(Some("123456"), &["AB".repeat(32)], 100, 100), Err(Refusal::Other(_))));
    assert_eq!(g.on(None, std::slice::from_ref(&k1), 100, 100), Err(Refusal::Wrong));
    assert_eq!(g.on(Some("654321"), std::slice::from_ref(&k1), 100, 100), Err(Refusal::Wrong));
    assert!(!g.run.exists());
    let a = g.on(Some("123456"), std::slice::from_ref(&k1), 100, 100).unwrap();
    assert_eq!(a, Auth { expires: 100 + rootdebug::LIFETIME, keys: vec![k1.clone()] });
    assert_eq!(rootdebug::read_in(&g.run), Some(a));
    assert_eq!(mode(&g.run), 0o644);
    assert!(!g.kept().exists());
    assert_eq!(g.status(100), "on");
    // no Keep in release, and a restart forgets
    assert!(g.keep().is_err());
    assert!(!g.expire(100 + rootdebug::LIFETIME - 1));
    assert!(g.expire(100 + rootdebug::LIFETIME));
    assert!(!g.run.exists());
    assert_eq!(g.status(100), "off");
    // removing the passcode turns it off
    g.on(Some("123456"), &[k2], 200, 200).unwrap();
    g.set_passcode(Some("123456"), None, 200).unwrap();
    assert!(!g.run.exists());
    // a kept file from a debug image is dropped
    std::fs::write(g.kept(), Auth { expires: 0, keys: vec![k1] }.render()).unwrap();
    assert_eq!(g.status(300), "off");
    g.start();
    assert!(!g.kept().exists());
}

#[test]
fn debug_confirm_only_any_computers_keep_after_restart() {
    let (_d, g) = guard(true);
    let keys = vec![key(1), key(2)];
    // no passcode, no code
    let a = g.on(None, &keys, 100, 100).unwrap();
    assert_eq!(a, Auth { expires: 0, keys: keys.clone() });
    assert_eq!(rootdebug::read_in(&g.run), Some(a.clone()));
    assert_eq!(mode(&g.kept()), 0o600);
    assert!(!g.expire(u64::MAX - 1));
    // restart: /run is empty, the kept copy waits for Keep
    std::fs::remove_file(&g.run).unwrap();
    g.start();
    assert_eq!(g.status(100), "pending");
    assert_eq!(g.keep().unwrap(), a);
    assert_eq!(g.status(100), "on");
    // Disable
    g.off();
    assert_eq!(g.status(100), "off");
    assert!(g.keep().is_err());
    assert!(g.on(None, &[], 100, 100).is_err());
    // removing the passcode leaves it alone in debug builds
    g.on(None, &keys, 100, 100).unwrap();
    g.set_passcode(None, Some("1234"), 100).unwrap();
    g.set_passcode(Some("1234"), None, 100).unwrap();
    assert_eq!(g.status(100), "on");
}

#[test]
fn a_failed_import_is_tried_again() {
    let (d, g) = guard(false);
    let user = d.path().join("user");
    std::fs::create_dir_all(&user).unwrap();
    // there, but not readable as a file
    std::fs::create_dir(passcode::file(&user)).unwrap();
    g.import(&user);
    assert!(!g.dir.join("imported").exists());
    std::fs::remove_dir(passcode::file(&user)).unwrap();
    passcode::set_in(&user, Some("2580")).unwrap();
    g.import(&user);
    assert!(g.check("2580", 0).is_ok());
}
