//! Keys and the remote: sidebar, pages, sub-pages, popups and Back, on a tablet with a keyboard and on TV.
use super::*;
use slint::{ModelRc, VecModel};

/// A window on the sidebar's selected row, focus shown.
fn started(tv: bool) -> Rig {
    let r = rig_as(tv);
    r.ui.global::<Backend>().set_page(0);
    if !tv {
        // the first arrow only shows the focus
        r.press(Key::DownArrow);
    }
    r.wait(480);
    r
}

fn walk_through_display(tv: bool) {
    let r = started(tv);
    let b = r.ui.global::<Backend>();
    assert_eq!(r.focus(), "Wi-Fi", "starts on the selected sidebar row");
    r.shot("sidebar");
    r.down_to("Display");
    assert_eq!(b.get_page(), 2, "moving through the sidebar shows the page");
    r.press(Key::RightArrow);
    r.shot("display");
    r.down_to("Always-on display");
    r.press(Key::Return);
    assert_eq!(b.get_display_view(), "aod");
    r.shot("aod");
    let first = if tv { "Always-on display" } else { "Back" };
    assert_eq!(r.focus(), first, "the sub-page's first stop");
    r.press(Key::Escape);
    assert_eq!(b.get_display_view(), "", "Back leaves the sub-page");
    assert_eq!(r.focus(), "Always-on display", "on the row that opened it");
    r.press(Key::Escape);
    assert_eq!(r.focus(), "Display", "Back in the page: its sidebar row");
    assert_eq!(r.backs.get(), 0);
    r.press(Key::Escape);
    assert_eq!(r.backs.get(), 1, "Back in the sidebar leaves the app");
}

#[test]
fn tv_walks_into_a_sub_page_and_back_out() {
    walk_through_display(true);
}

#[test]
fn tablet_keyboard_walks_into_a_sub_page_and_back_out() {
    walk_through_display(false);
}

#[test]
fn left_returns_to_the_selected_row() {
    let r = started(true);
    r.down_to("Security");
    r.press(Key::RightArrow);
    assert_eq!(r.focus(), "Passcode");
    r.press(Key::LeftArrow);
    assert_eq!(r.focus(), "Security", "not the row level with it");
    assert_eq!(r.ui.global::<Backend>().get_page(), 5);
}

#[test]
fn power_confirmation_starts_on_cancel_and_back_cancels() {
    let r = started(true);
    r.down_to("Power");
    r.press(Key::RightArrow);
    r.down_to("Restart…");
    r.press(Key::Return);
    let b = r.ui.global::<Backend>();
    assert_eq!(b.get_confirm(), "reboot");
    r.shot("power-confirm");
    assert_eq!(r.focus(), "Cancel");
    r.press(Key::Escape);
    assert_eq!(b.get_confirm(), "");
    assert_eq!(r.backs.get(), 0);
}

#[test]
fn pair_popup_traps_and_back_declines() {
    let r = started(true);
    let b = r.ui.global::<Backend>();
    let answers: Rc<RefCell<Vec<bool>>> = Rc::default();
    let a = answers.clone();
    b.on_answer_pair(move |yes| a.borrow_mut().push(yes));
    b.set_pair_name("Phone".into());
    r.wait(480);
    r.shot("pair");
    for k in [Key::LeftArrow, Key::LeftArrow, Key::DownArrow, Key::UpArrow] {
        r.press(k);
        assert!(["Cancel", "Pair"].contains(&r.focus().as_str()), "stays in the popup: {}", r.focus());
    }
    r.press(Key::Escape);
    assert_eq!(answers.borrow().as_slice(), &[false]);
}

#[test]
fn passcode_entry_starts_on_five_and_back_cancels() {
    let r = started(true);
    let b = r.ui.global::<Backend>();
    let cancels = Rc::new(Cell::new(0));
    let c = cancels.clone();
    b.on_pc_cancel(move || c.set(c.get() + 1));
    b.set_pc_title("Change passcode".into());
    b.set_pc_prompt("Enter your current passcode".into());
    b.set_pc_step("current".into());
    r.wait(480);
    assert_eq!(r.focus(), "5");
    r.shot("passcode");
    r.press(Key::Escape);
    assert_eq!(cancels.get(), 1);
}

#[test]
fn form_factor_choice_is_sent() {
    let r = started(true);
    let b = r.ui.global::<Backend>();
    b.set_developer(true);
    let chosen: Rc<RefCell<Vec<i32>>> = Rc::default();
    let c = chosen.clone();
    b.on_set_dev_form(move |i| c.borrow_mut().push(i));
    r.down_to("Developer");
    r.press(Key::RightArrow);
    r.down_to("Form factor");
    r.shot("developer");
    r.press(Key::RightArrow);
    assert_eq!(chosen.borrow().as_slice(), &[1]);
}

#[test]
fn back_leaves_adding_an_account() {
    let r = started(true);
    let b = r.ui.global::<Backend>();
    b.set_acc_online(true);
    let backs = Rc::new(Cell::new(0));
    let (c, weak) = (backs.clone(), r.ui.as_weak());
    b.on_acc_back(move || {
        c.set(c.get() + 1);
        weak.unwrap().global::<Backend>().set_acc_view("".into());
    });
    r.down_to("Accounts");
    r.press(Key::RightArrow);
    r.press(Key::Return);
    assert_eq!(b.get_acc_view(), "add");
    r.shot("accounts-add-keys");
    r.press(Key::Escape);
    assert_eq!((backs.get(), r.backs.get()), (1, 0));
}

#[test]
fn setup_password_popup_back_closes_it() {
    let r = started(true);
    let b = r.ui.global::<Backend>();
    b.set_setup(true);
    b.set_setup_count(3);
    b.set_setup_pos(0);
    b.set_setup_page(0);
    let got: Rc<RefCell<Vec<(String, bool)>>> = Rc::default();
    let (g, weak) = (got.clone(), r.ui.as_weak());
    b.on_answer_password(move |pw, ok| {
        g.borrow_mut().push((pw.to_string(), ok));
        weak.unwrap().global::<Backend>().set_ask_password("".into());
    });
    b.set_ask_password("Home".into());
    r.wait(480);
    r.shot("setup-password");
    r.press(Key::Escape); // out of the field
    assert!(got.borrow().is_empty());
    r.press(Key::Escape);
    assert_eq!(got.borrow().as_slice(), &[(String::new(), false)]);
}

#[test]
fn bluetooth_devices_rows_and_their_options_buttons() {
    let r = started(true);
    let b = r.ui.global::<Backend>();
    let dev = |id: &str, title: &str, paired: bool, kind: &str| NetRow { id: id.into(), title: title.into(), paired, kind: kind.into(), ..Default::default() };
    b.set_bt_available(true);
    b.set_bt_on(true);
    b.set_bt_rows(slint::ModelRc::new(slint::VecModel::from(vec![dev("/a", "Phone", true, "phone"), dev("/b", "Speaker", true, "speaker"), dev("/c", "Remote", false, "")])));
    r.down_to("Bluetooth");
    r.press(Key::RightArrow);
    r.down_to("Phone");
    r.press(Key::DownArrow);
    assert_eq!(r.focus(), "Speaker", "down: the next device");
    r.press(Key::RightArrow);
    assert_eq!(r.focus(), "Options for Speaker", "right: its options button");
    r.press(Key::DownArrow);
    assert_eq!(r.focus(), "Options for Remote", "down from the button: the next button");
    r.press(Key::UpArrow);
    r.press(Key::UpArrow);
    assert_eq!(r.focus(), "Options for Phone");
    r.press(Key::Return);
    assert_eq!(b.get_bt_open(), "/a", "OK opens its options");
    r.wait(480);
    r.shot("bt-options");
    r.press(Key::LeftArrow);
    assert_eq!(r.focus(), "Phone");
    r.press(Key::DownArrow);
    assert_eq!(r.focus(), "Connect", "down from the open row: its options");
    let acts: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let a = acts.clone();
    b.on_bt_action(move |id, what| a.borrow_mut().push((id.into(), what.into())));
    r.press(Key::RightArrow);
    assert_eq!(r.focus(), "Forget");
    r.press(Key::Return);
    assert!(acts.borrow().is_empty(), "Forget asks first");
    assert_eq!(b.get_bt_forget(), "/a");
    r.wait(480);
    r.shot("bt-forget");
    assert_eq!(r.focus(), "Cancel", "the question starts on Cancel");
    r.press(Key::RightArrow);
    r.press(Key::Return);
    assert_eq!(acts.borrow().as_slice(), &[("/a".to_string(), "forget".to_string())]);
    assert_eq!(b.get_bt_forget(), "");
}

/// Search results come in order: Down from the search field is the first place, then the next, then the map.
#[test]
fn location_results_in_order() {
    let r = started(false);
    let b = r.ui.global::<Backend>();
    r.down_to("Location");
    b.set_loc_state("online".into());
    r.press(Key::RightArrow);
    r.down_to("Search for a town or address");
    b.set_loc_results(Rc::new(slint::VecModel::from(
        ["One", "Two", "Three", "Four", "Five"].iter().map(|n| PlaceRow { name: (*n).into(), lat: 50.0, lon: 8.0 }).collect::<Vec<_>>(),
    )).into());
    r.wait(100);
    let mut seen = Vec::new();
    for _ in 0..5 {
        r.press(Key::DownArrow);
        seen.push(r.focus());
    }
    assert_eq!(seen, ["One", "Two", "Three", "Four", "Five"]);
    r.shot("location-results-keys");
}

#[test]
fn speech_languages_by_keys() {
    let r = started(false);
    let b = r.ui.global::<Backend>();
    r.down_to("Display");
    r.press(Key::RightArrow);
    let row = |code: &str, name: &str, installed, active, percent| SpeechRow {
        code: code.into(),
        name: name.into(),
        size: "46 MB".into(),
        installed,
        active,
        percent,
        error: "".into(),
    };
    let on = vec![row("de", "Deutsch", true, true, -1), row("en", "English (US)", true, false, -1)];
    let spare = vec![on[1].clone()];
    let more = vec![row("fr", "Français", false, false, 37), row("it", "Italiano", false, false, -1)];
    // no taunus-voice here: the rows come from the test
    b.on_speech_open(|| {});
    b.set_speech_in_use(1);
    b.set_speech_on(ModelRc::new(VecModel::from(on)));
    b.set_speech_more(ModelRc::new(VecModel::from(more)));
    b.set_speech_spare(ModelRc::new(VecModel::from(spare)));
    r.down_to("Speech recognition");
    r.press(Key::Return);
    assert_eq!(b.get_display_view(), "speech");
    r.settle();
    r.shot("speech");
    let asked = Rc::new(RefCell::new(String::new()));
    let a = asked.clone();
    b.on_speech_active(move |c, on| *a.borrow_mut() = format!("{c} {on}"));
    r.down_to("English (US)");
    r.press(Key::Return);
    assert_eq!(*asked.borrow(), "en true", "OK turns a language on");
    r.press(Key::Escape);
    assert_eq!(b.get_display_view(), "", "Back leaves the sub-page");
    assert_eq!(r.focus(), "Speech recognition", "on the row that opened it");
}
