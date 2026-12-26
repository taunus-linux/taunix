//! Exhaustive checks of the navigation state machine (ported from tests/test_nav.py).
use std::collections::HashSet;
use taunus_nav::{Event, Nav, State, State::*};

fn fresh(state: State, under: State) -> Nav {
    Nav { state, under }
}

fn run(state: State, events: &[Event]) -> Nav {
    let mut n = fresh(state, state);
    for &e in events {
        n.fire(e);
    }
    n
}

#[test]
fn every_event_lands_in_a_defined_state() {
    for s in State::ALL {
        for u in State::BASE {
            if s.is_base() && u != s {
                continue;
            }
            for e in Event::ALL {
                let mut n = fresh(s, u);
                let ok = n.fire(e).is_some();
                assert!(n.under.is_base(), "{s:?}/{u:?} {e:?}");
                assert_eq!(ok, fresh(s, u).can(e));
                if !ok {
                    assert_eq!((n.state, n.under), (s, u), "rejected event changed state");
                }
            }
        }
    }
}

#[test]
fn names_round_trip() {
    for s in State::ALL {
        assert_eq!(State::from_name(s.name()), Some(s));
    }
    for e in Event::ALL {
        assert_eq!(Event::from_name(e.name()), Some(e));
    }
    let names: Vec<_> = Event::ALL.iter().map(|e| e.name()).collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted, "Event::ALL must stay sorted by name");
    assert_eq!(Event::from_name("teleport"), None);
}

#[test]
fn all_states_reachable_and_consistent() {
    let mut seen = HashSet::new();
    let mut todo = vec![(Home, Home)];
    while let Some(cur) = todo.pop() {
        if !seen.insert(cur) {
            continue;
        }
        for e in Event::ALL {
            let mut n = fresh(cur.0, cur.1);
            n.fire(e);
            todo.push((n.state, n.under));
        }
    }
    let states: HashSet<_> = seen.iter().map(|p| p.0).collect();
    assert_eq!(states, State::ALL.into_iter().collect());
    assert!(seen.iter().all(|&(_, u)| u.is_base()));
    assert!(
        seen.iter().filter(|p| p.0.is_base()).all(|&(s, u)| s == u),
        "Home/App must be their own under"
    );
}

#[test]
fn scenarios() {
    use Event::*;
    assert_eq!(run(Home, &[AppShown]).state, App);
    assert_eq!(run(Home, &[AppShown, AppGone]).state, Home);
    assert_eq!(run(App, &[GoHome]).state, Home);
    assert_eq!(run(App, &[DragStart, ReleaseHome]).state, Home);
    assert_eq!(run(App, &[DragStart, ReleaseCancel]).state, App);
    assert_eq!(run(App, &[DragStart, Hold]).state, Recents);
    assert_eq!(run(App, &[DragStart, Hold, Close]).state, App);
    assert_eq!(run(Home, &[DragStart, Hold, Select]).state, App);
    assert_eq!(run(App, &[ShowRecents, Cleared]).state, Home);
    let mut n = run(App, &[ScreenOff]);
    assert_eq!(n.state, Off);
    for e in [GoHome, ShowRecents, DragStart, Close, Select] {
        assert!(n.fire(e).is_none(), "{e:?} must be ignored while the screen is off");
    }
    assert!(n.fire(ScreenOn).is_some());
    assert_eq!(n.state, App);
    // the drag accepts nothing but its own release (and the compositor's app_shown/app_gone)
    for e in Event::ALL {
        if matches!(e, AppShown | AppGone) {
            continue;
        }
        assert_eq!(
            fresh(Drag, Home).can(e),
            matches!(e, ReleaseHome | ReleaseCancel | Hold),
            "{e:?}"
        );
    }
    // app closes while recents is up: under follows, closing recents lands on Home
    assert_eq!(run(App, &[ShowRecents, AppGone, Close]).state, Home);
}

#[test]
fn changed_flag() {
    use Event::*;
    let mut n = fresh(App, App);
    assert!(!n.fire(QuickSwitch).unwrap().changed);
    assert!(n.fire(DragStart).unwrap().changed);
    let mut n = fresh(Drag, Home);
    assert!(n.fire(AppShown).unwrap().changed, "under changed Home -> App");
}

/// Keys and remotes: Back in Recents, Home twice, Home in Recents; nothing while the screen is off.
#[test]
fn keys() {
    for u in [App, Home] {
        let mut n = fresh(Recents, u);
        assert!(n.fire(Event::Close).is_some());
        assert_eq!(n.state, u);
    }
    let mut n = fresh(Home, Home);
    assert!(n.fire(Event::ShowRecents).is_some());
    assert_eq!(n.state, Recents);
    let mut n = fresh(Recents, App);
    assert!(n.fire(Event::GoHome).is_some());
    assert_eq!(n.state, Home);
    for e in [Event::GoHome, Event::ShowRecents] {
        assert!(fresh(Off, App).fire(e).is_none(), "{e:?}");
    }
}
