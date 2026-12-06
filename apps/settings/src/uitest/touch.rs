//! Popups and pages driven by touch and typing.
use super::*;

#[test]
fn setup_wifi_password_popup_takes_typing() {
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_setup(true);
    b.set_setup_count(3);
    b.set_setup_pos(0);
    b.set_setup_page(0);
    let got: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let g = got.clone();
    b.on_answer_password(move |pw, ok| g.borrow_mut().push((pw.to_string(), ok)));
    b.set_ask_password("Home".into());
    r.settle();
    // the popup is up: typing goes into its field without tapping it first
    r.type_text("hunter22x");
    r.key(slint::platform::Key::Return);
    assert_eq!(got.borrow().as_slice(), &[("hunter22x".to_string(), true)], "the password typed into the popup must arrive");
}

#[test]
fn tapping_the_popup_field_then_typing() {
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_setup(true);
    b.set_setup_count(3);
    b.set_setup_pos(0);
    b.set_setup_page(0);
    let got: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let g = got.clone();
    b.on_answer_password(move |pw, ok| g.borrow_mut().push((pw.to_string(), ok)));
    b.set_ask_password("Home".into());
    r.settle();
    r.tap(640.0, 226.0);
    r.type_text("hunter22x");
    r.key(slint::platform::Key::Return);
    assert_eq!(got.borrow().as_slice(), &[("hunter22x".to_string(), true)]);
}

type Sent = Rc<RefCell<Vec<(String, String, String, String)>>>;

fn accounts_rig(kind: &str) -> (Rig, Sent) {
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_page(9);
    b.set_acc_online(true);
    b.set_acc_ms_ready(true);
    b.set_acc_kind(kind.into());
    b.set_acc_view("form".into());
    let sent: Sent = Rc::default();
    let s = sent.clone();
    b.on_acc_submit(move |n, u, us, se| s.borrow_mut().push((n.to_string(), u.to_string(), us.to_string(), se.to_string())));
    r.settle();
    (r, sent)
}

fn shots() -> Option<String> {
    std::env::var("TAUNUS_UITEST_SHOTS").ok()
}

#[test]
fn passcode_entry_covers_the_window() {
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_page(5);
    b.set_pc_enabled(true);
    b.set_pc_step("current".into());
    b.set_pc_title("Change passcode".into());
    b.set_pc_prompt("Enter your current passcode".into());
    b.set_pc_length(6);
    b.set_pc_filled(2);
    r.settle();
    if let Some(d) = shots() {
        r.png(&format!("{d}/passcode-change.png"));
    }
    b.set_pc_step("new".into());
    b.set_pc_prompt("Choose a passcode of 4 to 32 digits".into());
    b.set_pc_length(0);
    b.set_pc_filled(5);
    r.settle();
    if let Some(d) = shots() {
        r.png(&format!("{d}/passcode-new.png"));
    }
}

#[test]
fn account_popups_take_typing_at_once_and_enter_moves_on() {
    // (kind, what is typed with Enter after each, what is sent)
    let cases: &[(&str, &[&str], (&str, &str, &str, &str))] = &[
        ("claude", &["sk-ant-x1"], ("", "", "", "sk-ant-x1")),
        ("icloud", &["me@icloud.com", "abcd-efgh"], ("", "", "me@icloud.com", "abcd-efgh")),
        ("caldav", &["cal.example.org", "me", "pw"], ("", "cal.example.org", "me", "pw")),
        ("ics", &["https://x.org/a.ics", "Fixtures"], ("Fixtures", "https://x.org/a.ics", "", "")),
        ("homeassistant", &["http://ha.local:8123", "tok"], ("", "http://ha.local:8123", "", "tok")),
    ];
    for (kind, typed, want) in cases {
        let (r, sent) = accounts_rig(kind);
        if let Some(d) = shots() {
            r.png(&format!("{d}/popup-{kind}.png"));
        }
        if *kind == "claude" {
            // Enter with nothing typed adds nothing
            r.key(slint::platform::Key::Return);
            assert!(sent.borrow().is_empty(), "{kind}: nothing to add yet");
        }
        for t in typed.iter() {
            r.type_text(t);
            r.key(slint::platform::Key::Return);
        }
        let want = (want.0.to_string(), want.1.to_string(), want.2.to_string(), want.3.to_string());
        assert_eq!(sent.borrow().as_slice(), &[want], "{kind}");
    }
}

#[test]
fn pictures_of_the_accounts_screens() {
    let Some(d) = shots() else { return };
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_page(9);
    b.set_acc_online(true);
    b.set_acc_ms_ready(true);
    b.set_acc_rows(Rc::new(slint::VecModel::from(vec![
        AccountRow { id: 1, title: "me@gmail.com".into(), subtitle: "Google · 3 calendars".into(), kind: "google".into(), error: false },
        AccountRow { id: 2, title: "Home".into(), subtitle: "Home Assistant".into(), kind: "homeassistant".into(), error: false },
    ])).into());
    r.png(&format!("{d}/accounts-list.png"));
    b.set_acc_view("add".into());
    r.png(&format!("{d}/accounts-add.png"));
    b.set_acc_kind("microsoft".into());
    b.set_acc_view("microsoft".into());
    b.set_acc_login_stage("code".into());
    b.set_acc_ms_code("ABCD1234".into());
    b.set_acc_ms_url("microsoft.com/devicelogin".into());
    r.png(&format!("{d}/popup-microsoft.png"));
    b.set_acc_kind("google".into());
    b.set_acc_view("google".into());
    b.set_acc_login_stage("starting".into());
    r.png(&format!("{d}/google-starting.png"));
    b.set_acc_login_stage("error".into());
    b.set_acc_error("Sign-in was declined.".into());
    r.png(&format!("{d}/google-error.png"));
}

#[test]
fn google_is_greyed_out_in_a_build_without_it() {
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_page(9);
    b.set_acc_online(true);
    b.set_acc_view("add".into());
    let chosen: Rc<RefCell<Vec<String>>> = Rc::default();
    let c = chosen.clone();
    b.on_acc_choose(move |k| c.borrow_mut().push(k.to_string()));
    b.set_acc_google(false);
    // the page slides in first
    r.wait(500);
    if let Some(d) = shots() {
        r.png(&format!("{d}/accounts-add-no-google.png"));
    }
    r.tap(840.0, 213.0);
    assert!(chosen.borrow().is_empty(), "a greyed row does nothing");
    b.set_acc_google(true);
    r.settle();
    r.tap(840.0, 213.0);
    assert_eq!(chosen.borrow().as_slice(), &["google".to_string()]);
}

/// A map of grey squares (the real tiles need the internet).
fn fake_tiles() -> slint::ModelRc<MapTile> {
    let mut px = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(256, 256);
    for (i, p) in px.make_mut_slice().iter_mut().enumerate() {
        let edge = i % 256 == 0 || i / 256 == 0;
        *p = if edge { slint::Rgb8Pixel::new(180, 180, 180) } else { slint::Rgb8Pixel::new(236, 232, 224) };
    }
    let img = slint::Image::from_rgb8(px);
    let tiles: Vec<MapTile> = (0..16).map(|i| MapTile { img: img.clone(), x: (i % 4) as f32 * 256.0, y: (i / 4) as f32 * 256.0 - 60.0, size: 256.0 }).collect();
    Rc::new(slint::VecModel::from(tiles)).into()
}

#[test]
fn location_map_drags_without_scrolling_the_page() {
    let r = rig();
    let b = r.ui.global::<Backend>();
    b.set_page(11);
    b.set_loc_state("online".into());
    b.set_loc_name("Frankfurt am Main, Hessen, Deutschland".into());
    b.set_map_tiles(fake_tiles());
    let moved: Rc<Cell<(f32, f32)>> = Rc::default();
    let m = moved.clone();
    b.on_map_pan(move |dx, dy| m.set((m.get().0 + dx, m.get().1 + dy)));
    let sizes: Rc<RefCell<Vec<(f32, f32)>>> = Rc::default();
    let sz = sizes.clone();
    b.on_map_resized(move |w, h| sz.borrow_mut().push((w, h)));
    r.settle();
    r.wait(300);
    let n = sizes.borrow().len();
    r.wait(300);
    assert_eq!(sizes.borrow().len(), n, "the map keeps its size: {:?}", sizes.borrow());
    r.shot("location");
    // drag up and left across the map
    let at = |x: f32, y: f32| slint::LogicalPosition::new(x, y);
    r.win.dispatch_event(WindowEvent::PointerMoved { position: at(700.0, 560.0) });
    r.win.dispatch_event(WindowEvent::PointerPressed { position: at(700.0, 560.0), button: PointerEventButton::Left });
    for i in 1..=10 {
        r.win.dispatch_event(WindowEvent::PointerMoved { position: at(700.0 - i as f32 * 10.0, 560.0 - i as f32 * 10.0) });
        r.wait(16);
    }
    r.win.dispatch_event(WindowEvent::PointerReleased { position: at(600.0, 460.0), button: PointerEventButton::Left });
    r.settle();
    assert_eq!(moved.get(), (-100.0, -100.0), "the whole drag moves the map: {:?}", moved.get());
    if let Some(d) = shots() {
        b.set_loc_results(Rc::new(slint::VecModel::from(vec![
            PlaceRow { name: "Frankfurt am Main, Hessen, Deutschland".into(), lat: 50.11, lon: 8.68 },
            PlaceRow { name: "Frankfurt (Oder), Brandenburg, Deutschland".into(), lat: 52.34, lon: 14.55 },
        ])).into());
        r.png(&format!("{d}/location-results.png"));
        r.ui.global::<Theme>().set_text_scale(1.4);
        r.png(&format!("{d}/location-results-large.png"));
        b.set_loc_results(slint::ModelRc::default());
        r.png(&format!("{d}/location-large.png"));
        r.ui.global::<Theme>().set_text_scale(1.2);
        b.set_loc_results(slint::ModelRc::default());
        b.set_loc_name("".into());
        b.set_loc_state("offline".into());
        r.png(&format!("{d}/location-offline.png"));
        b.set_loc_state("skipped".into());
        r.png(&format!("{d}/location-skipped.png"));
        b.set_loc_state("online".into());
        b.set_loc_full(true);
        r.png(&format!("{d}/location-full.png"));
    }
}
