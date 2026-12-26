//! The setup phone and the first passcode: it presses keys, authd's window does the rest.
use super::*;
use std::cell::RefCell;

thread_local! {
    /// what linkd asked authd, and whether there is a passcode / an open window
    static SENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static AUTHD: RefCell<(bool, bool)> = const { RefCell::new((false, false)) };
}

fn authd(line: &str) -> Result<String, String> {
    SENT.with(|s| s.borrow_mut().push(line.into()));
    let (set, open) = AUTHD.with(|a| *a.borrow());
    Ok(match line {
        "status" if set => "set 6 0".into(),
        "status" => "none".into(),
        "passcode state" => (if open { "open" } else { "idle" }).into(),
        "passcode open on" if !set => {
            AUTHD.with(|a| a.borrow_mut().1 = true);
            "ok".into()
        }
        "passcode open on" => "refused".into(),
        l if l.starts_with("passcode key ") && open => "ok".into(),
        l if l.starts_with("passcode key ") => "closed".into(),
        "passcode close" => {
            AUTHD.with(|a| a.borrow_mut().1 = false);
            "ok".into()
        }
        _ => "refused".into(),
    })
}

fn setup_phone() -> (Env, Phone) {
    SENT.with(|s| s.borrow_mut().clear());
    AUTHD.with(|a| *a.borrow_mut() = (false, false));
    let mut e = env();
    e.hub.settings.authd = authd;
    e.state(false, false);
    let mut p = e.connect(1, Link::Bluetooth);
    e.type_code(&mut p, None).unwrap();
    assert_eq!(e.hub.peers()[0].role, Role::Setup);
    (e, p)
}

#[test]
fn the_setup_phone_opens_the_window_and_presses_keys() {
    let (mut e, mut p) = setup_phone();
    let r = e.call(&mut p, "setup.passcode", json!({"do": "open"})).unwrap();
    assert_eq!(r, json!({"set": false, "open": true}));
    for k in ["1", "2", "3", "4", "ok"] {
        assert!(e.call(&mut p, "setup.passcode", json!({"do": "key", "key": k})).is_ok());
    }
    assert!(SENT.with(|s| s.borrow().contains(&"passcode key 4".to_string())));
    // what is no key is not passed on
    for k in [json!("10"), json!("x"), json!(null)] {
        assert!(e.call(&mut p, "setup.passcode", json!({"do": "key", "key": k})).is_err());
    }
    assert!(!SENT.with(|s| s.borrow().iter().any(|l| l.contains("10") || l.ends_with(" x"))));
    // closed: the keys have nowhere to go
    e.call(&mut p, "setup.passcode", json!({"do": "close"})).unwrap();
    assert!(e.call(&mut p, "setup.passcode", json!({"do": "key", "key": "1"})).is_err());
}

#[test]
fn only_the_setup_phone_may_and_only_for_the_first_passcode() {
    let (mut e, mut p) = setup_phone();
    // a guest or companion cannot
    let mut g = e.connect(2, Link::Bluetooth);
    assert!(e
        .call(&mut g, "setup.passcode", json!({"do": "open"}))
        .is_err_and(|x| x.code == taunus_companion_proto::Code::Forbidden));
    // once there is a passcode, authd refuses to open it again
    AUTHD.with(|a| a.borrow_mut().0 = true);
    assert!(e.call(&mut p, "setup.passcode", json!({"do": "open"})).is_err());
    assert_eq!(
        e.call(&mut p, "setup.passcode", json!({"do": "state"})).unwrap(),
        json!({"set": true, "open": false})
    );
}

#[test]
fn setup_ends_only_with_a_passcode() {
    let (mut e, mut p) = setup_phone();
    assert!(e.call(&mut p, "setup.finish", json!({})).is_err_and(|x| x.text.contains("passcode")));
    assert!(e.requests().1.iter().all(|r| r.m != "setup.finish"));
    AUTHD.with(|a| a.borrow_mut().0 = true);
    e.call(&mut p, "setup.finish", json!({})).ok();
    assert!(e.requests().1.iter().any(|r| r.m == "setup.finish"));
}
