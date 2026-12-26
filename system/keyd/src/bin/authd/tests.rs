//! authd: who may say what.
use super::*;

fn setup() -> (tempfile::TempDir, Conf, Guard) {
    let d = tempfile::tempdir().unwrap();
    let c = Conf {
        dir: d.path().join("authd"),
        socket: "".into(),
        public: "".into(),
        passcode_dir: d.path().join("user"),
        shell: "".into(),
        settings: "".into(),
        link: "".into(),
        run: d.path().join("rootdebug"),
        reset: d.path().join("factory-reset"),
        window: window::Conf::default(),
        shell_socket: "".into(),
    };
    std::fs::create_dir_all(&c.dir).unwrap();
    std::fs::create_dir_all(&c.passcode_dir).unwrap();
    let g = Guard::new(c.dir.clone(), c.run.clone(), false);
    (d, c, g)
}

#[test]
fn right_code_gives_a_token_that_verifies_wrong_code_does_not() {
    let (_d, c, g) = setup();
    let key = SigningKey::from_bytes(&[9u8; 32]);
    let nonce = "ab".repeat(16);
    // no passcode: no proofs
    assert_eq!(
        sign_for(&g, &key, 1000, &format!("attest vault.open {nonce} 123456"), 0).err(),
        Some(Refusal::NoPasscode)
    );
    handle(&c, &g, &key, Peer::Window, 1000, "passcode - 123456", 0).unwrap();
    let t = sign_for(&g, &key, 1000, &format!("attest vault.open {nonce} 123456"), 0).ok().unwrap();
    let pk = key.verifying_key().to_bytes();
    assert!(attest::verify_with(&pk, &t, "vault.open", &nonce, attest::now()).is_ok());
    assert_eq!(
        sign_for(&g, &key, 1000, &format!("attest vault.open {nonce} 123457"), 0).err(),
        Some(Refusal::Wrong)
    );
    assert!(matches!(sign_for(&g, &key, 1000, "attest Vault x 1", 0), Err(Refusal::Other(_))));
}

#[test]
fn only_the_window_changes_the_passcode() {
    let (_d, c, g) = setup();
    let key = SigningKey::from_bytes(&[9u8; 32]);
    let h = |who, line: &str| handle(&c, &g, &key, who, 1000, line, 0);
    for who in [Peer::Shell, Peer::Settings] {
        assert!(matches!(h(who, "passcode - 123456"), Err(Refusal::Other(_))), "{who:?} set it");
        // they can only ask for the window, of the kind that fits
        assert_eq!(h(who, "passcode open on").unwrap(), ("ok".into(), Act::Open("on")));
        assert!(matches!(h(who, "passcode open sideways"), Err(Refusal::Other(_))));
        assert_eq!(h(who, "passcode state").unwrap().1, Act::State);
        assert_eq!(h(who, "passcode close").unwrap().1, Act::Close);
    }
    assert!(!g.has_passcode());
    // the window talks over its own socket pair, not as a program of the session
    assert!(matches!(h(Peer::Window, "rootdebug off"), Err(Refusal::Other(_))));
    assert!(matches!(h(Peer::Window, "passcode open on"), Err(Refusal::Other(_))));
    assert_eq!(h(Peer::Window, "passcode - 123456").unwrap().0, "ok");
    assert!(g.has_passcode());
    assert_eq!(h(Peer::Window, "check 123456").unwrap().0, "ok");
    // linkd (the setup phone) opens the first-passcode window and presses keys; nothing else
    assert_eq!(h(Peer::Link, "passcode key 7").unwrap().1, Act::Key("7"));
    assert_eq!(h(Peer::Link, "passcode key ok").unwrap().1, Act::Key("ok"));
    assert!(h(Peer::Link, "passcode key 10").is_err() && h(Peer::Link, "passcode key").is_err());
    assert_eq!(h(Peer::Link, "passcode open on").unwrap().1, Act::Open("on"));
    for line in [
        "passcode open change",
        "passcode open off",
        "passcode 123456 654321",
        "rootdebug off",
        "attest a.b c d",
        "factory-reset 123456",
    ] {
        assert!(h(Peer::Link, line).is_err(), "{line}");
    }
    for who in [Peer::Shell, Peer::Settings] {
        assert!(h(who, "passcode key 1").is_err());
    }
}

#[test]
fn the_window_kind_has_to_fit_what_there_is() {
    let (_d, c, g) = setup();
    let mut win = None;
    // no passcode: only the first one can be set; one is set: it is changed or removed
    assert_eq!(open_window(&c, &g, &mut win, "change"), "refused");
    assert_eq!(open_window(&c, &g, &mut win, "off"), "refused");
    g.set_passcode(None, Some("123456"), 0).unwrap();
    assert_eq!(open_window(&c, &g, &mut win, "on"), "refused");
    assert!(win.is_none());
}

#[test]
fn the_user_file_never_counts_and_checks_are_counted() {
    let (_d, c, g) = setup();
    let key = SigningKey::from_bytes(&[9u8; 32]);
    let h = |who, line: &str| handle(&c, &g, &key, who, 1000, line, 0);
    // the user's programs may write their file: it is not a passcode
    passcode::set_in(&c.passcode_dir, Some("111111")).unwrap();
    assert_eq!(h(Peer::Shell, "check 111111").err(), Some(Refusal::NoPasscode));
    assert_eq!(h(Peer::Shell, "status").unwrap().0, "none");
    h(Peer::Window, "passcode - 246810").unwrap();
    assert_eq!(h(Peer::Shell, "status").unwrap().0, "set 6 0");
    assert_eq!(h(Peer::Shell, "check 246810").unwrap().0, "ok");
    assert_eq!(h(Peer::Settings, "check 111111").err(), Some(Refusal::Wrong));
    // five wrong in a row: a delay (also in the status), also for the right code
    for _ in 0..3 {
        assert_eq!(h(Peer::Shell, "check 000000").err(), Some(Refusal::Wrong));
    }
    assert_eq!(h(Peer::Shell, "check 000000").err(), Some(Refusal::Wait(30)));
    assert_eq!(h(Peer::Shell, "status").unwrap().0, "set 6 30");
    assert!(matches!(h(Peer::Shell, "check 246810"), Err(Refusal::Wait(_))));
}

#[test]
fn requests_by_peer_and_build_type() {
    let (_d, c, g) = setup();
    let key = SigningKey::from_bytes(&[9u8; 32]);
    let k = "ab".repeat(32);
    let h = |g: &Guard, who, line: &str| handle(&c, g, &key, who, 1000, line, 100);
    // only the shell turns rooted debugging on or off, or asks for proofs
    assert!(matches!(
        h(&g, Peer::Settings, &format!("rootdebug on 123456 {k}")),
        Err(Refusal::Other(_))
    ));
    assert!(matches!(h(&g, Peer::Settings, "rootdebug off"), Err(Refusal::Other(_))));
    assert!(matches!(
        h(&g, Peer::Settings, &format!("attest a.b {} 123456", "ab".repeat(16))),
        Err(Refusal::Other(_))
    ));
    // release: the passcode first, 6+ digits, the right one
    assert_eq!(h(&g, Peer::Shell, &format!("rootdebug on - {k}")).err(), Some(Refusal::NoPasscode));
    assert_eq!(h(&g, Peer::Window, "passcode - 1234").unwrap().0, "ok");
    assert_eq!(h(&g, Peer::Shell, &format!("rootdebug on 1234 {k}")).err(), Some(Refusal::Short));
    assert_eq!(h(&g, Peer::Window, "passcode 9999 123456").err(), Some(Refusal::Wrong));
    assert_eq!(h(&g, Peer::Window, "passcode 1234 123456").unwrap().0, "ok");
    assert_eq!(h(&g, Peer::Shell, &format!("rootdebug on 654321 {k}")).err(), Some(Refusal::Wrong));
    assert_eq!(
        h(&g, Peer::Shell, &format!("rootdebug on 123456 {k}")).unwrap(),
        ("ok".into(), Act::Start)
    );
    assert_eq!(h(&g, Peer::Shell, "rootdebug status").unwrap().0, "on");
    assert!(matches!(h(&g, Peer::Shell, "rootdebug keep"), Err(Refusal::Other(_))));
    // removing the passcode stops it
    assert_eq!(h(&g, Peer::Window, "passcode 123456 -").unwrap(), ("ok".into(), Act::Stop));
    assert_eq!(h(&g, Peer::Shell, "rootdebug status").unwrap().0, "off");
    // debug: a tap is enough, for every allowed computer, kept after a restart
    let dbg = Guard::new(c.dir.clone(), c.run.clone(), true);
    let k2 = "cd".repeat(32);
    assert_eq!(
        h(&dbg, Peer::Shell, &format!("rootdebug on - {k} {k2}")).unwrap(),
        ("ok".into(), Act::Start)
    );
    std::fs::remove_file(&c.run).unwrap();
    assert_eq!(h(&dbg, Peer::Shell, "rootdebug status").unwrap().0, "pending");
    assert_eq!(h(&dbg, Peer::Shell, "rootdebug keep").unwrap(), ("ok".into(), Act::Start));
    assert_eq!(rootdebug::read_in(&c.run).unwrap().keys, vec![k, k2]);
    assert_eq!(h(&dbg, Peer::Shell, "rootdebug off").unwrap(), ("ok".into(), Act::Stop));
    assert_eq!(h(&dbg, Peer::Shell, "rootdebug status").unwrap().0, "off");
}

#[test]
fn factory_reset() {
    let (_d, c, g) = setup();
    let key = SigningKey::from_bytes(&[9u8; 32]);
    let uid = 1000;
    let h = |who, line: &str| handle(&c, &g, &key, who, uid, line, 100);
    // only the shell
    assert!(matches!(h(Peer::Settings, "factory-reset -"), Err(Refusal::Other(_))));
    assert!(!c.reset.exists());
    // no passcode: `-` is enough, a code is not
    assert_eq!(h(Peer::Shell, "factory-reset 123456").err(), Some(Refusal::NoPasscode));
    assert_eq!(h(Peer::Shell, "factory-reset -").unwrap(), ("ok".into(), Act::Reboot));
    assert!(c.reset.exists());
    std::fs::remove_file(&c.reset).unwrap();
    // with a passcode: only the right one
    h(Peer::Window, "passcode - 123456").unwrap();
    assert_eq!(h(Peer::Shell, "factory-reset -").err(), Some(Refusal::Wrong));
    assert_eq!(h(Peer::Shell, "factory-reset 654321").err(), Some(Refusal::Wrong));
    assert!(!c.reset.exists());
    assert_eq!(h(Peer::Shell, "factory-reset 123456").unwrap().1, Act::Reboot);
    std::fs::remove_file(&c.reset).unwrap();
    h(Peer::Window, "passcode 123456 246810").unwrap();
    assert_eq!(h(Peer::Shell, "factory-reset 123456").err(), Some(Refusal::Wrong));
    // wrong codes count: after enough of them even the right one waits
    for _ in 0..4 {
        let _ = h(Peer::Shell, "factory-reset 000000");
    }
    assert!(matches!(h(Peer::Shell, "factory-reset 246810"), Err(Refusal::Wait(_))));
    assert!(!c.reset.exists());
    // a wall clock set forward does not end the wait
    assert!(matches!(
        handle(&c, &g, &key, Peer::Shell, uid, "factory-reset 246810", 100_000),
        Err(Refusal::Wait(_))
    ));
    assert!(!c.reset.exists());
}
