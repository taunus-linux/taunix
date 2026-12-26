use super::rig::rig;
use crate::slint::platform::Key;
use crate::slint::ComponentHandle as _;
use crate::{Ask, Kind};
use taunus_fs::chooser::{Mode, Request};

#[test]
fn make_copy_rename_delete() {
    let r = rig(None, false);
    let home = r.home.path().to_path_buf();
    r.shot("manage");
    r.files().invoke_new_folder();
    r.files().set_input("Work".into());
    r.shot("new-folder");
    r.files().invoke_confirm();
    assert!(home.join("Work").is_dir());

    // copy onto a taken name: nothing happens before the answer
    r.files().invoke_open(r.row("notes.txt"));
    assert!(r.files().get_selecting());
    r.shot("selected");
    r.files().invoke_copy();
    r.files().invoke_open(r.row("Documents"));
    r.shot("paste");
    r.files().invoke_paste();
    assert_eq!(r.files().get_ask(), Ask::Clash);
    r.shot("clash");
    assert_eq!(std::fs::read_to_string(home.join("Documents/notes.txt")).unwrap(), "older");
    r.files().invoke_clash(1);
    r.shot("busy");
    r.finish_job();
    assert_eq!(std::fs::read_to_string(home.join("Documents/notes (2).txt")).unwrap(), "hello");
    assert_eq!(r.files().get_ask(), Ask::None);

    r.files().invoke_hold(r.row("notes (2).txt"));
    r.files().invoke_rename();
    r.files().set_input("notes.txt".into());
    r.files().invoke_confirm();
    assert_eq!(r.files().get_ask(), Ask::Error);
    r.shot("error");
    r.files().invoke_dismiss();
    r.files().invoke_delete();
    assert_eq!(r.files().get_ask(), Ask::Delete);
    r.shot("delete");
    r.files().invoke_dismiss();
    assert!(home.join("Documents/notes (2).txt").exists());
    r.files().invoke_delete();
    r.files().invoke_confirm();
    r.finish_job();
    assert!(!home.join("Documents/notes (2).txt").exists());
}

#[test]
fn by_keys() {
    let r = rig(None, true);
    r.shot("tv");
    for _ in 0..6 {
        if r.focus() == "Documents" {
            break;
        }
        r.key(Key::DownArrow);
    }
    assert_eq!(r.focus(), "Documents");
    r.key(Key::Return);
    assert!(r.control.borrow().browser.dir.ends_with("Documents"));
    r.key(Key::Escape);
    assert!(!r.control.borrow().browser.can_up());
    // a dialog takes Back first
    r.files().invoke_new_folder();
    r.settle();
    assert_eq!(r.focus(), "Name");
    // the first Back leaves the typing, the second the popup
    r.key(Key::Escape);
    r.key(Key::Escape);
    assert_eq!(r.files().get_ask(), Ask::None);
}

#[test]
fn chooser_save_asks_before_replacing() {
    let r = rig(
        Some(Request { mode: Mode::Save, name: Some("new.txt".into()), ..Default::default() }),
        false,
    );
    assert_eq!(r.files().get_kind(), Kind::Save);
    r.shot("save");
    r.files().invoke_open(r.row("notes.txt"));
    assert_eq!(r.files().get_name(), "notes.txt");
    r.files().invoke_accept();
    assert_eq!(r.files().get_ask(), Ask::Replace);
    r.shot("replace");
    assert!(r.control.borrow().answer.is_none());
    r.files().invoke_confirm();
    let answer = r.control.borrow().answer.clone().unwrap();
    assert!(answer[0].ends_with("notes.txt"));
    for bad in ["../x", ".profile", "Documents", "a\0b"] {
        r.files().set_name(bad.into());
        r.files().invoke_accept();
        assert_eq!(r.files().get_ask(), Ask::Error, "{bad}");
        r.files().invoke_dismiss();
    }
}

#[test]
fn chooser_open_and_folder() {
    let r = rig(Some(Request { mode: Mode::OpenMany, ..Default::default() }), false);
    r.files().invoke_open(r.row("notes.txt"));
    r.files().invoke_open(r.row("photo.jpg"));
    r.shot("open-many");
    r.files().invoke_accept();
    assert_eq!(r.control.borrow().answer.as_ref().unwrap().len(), 2);
    drop(r);
    let r = rig(Some(Request { mode: Mode::Folder, ..Default::default() }), false);
    r.shot("folder");
    r.files().invoke_cancel();
    assert_eq!(r.control.borrow().answer, Some(Vec::new()));
}

#[test]
fn pictures_and_music() {
    let r = rig(None, false);
    let home = r.home.path().to_path_buf();
    // a real picture, and a sound that only has to be listed: nothing is played in tests
    image::RgbImage::from_fn(800, 500, |x, y| image::Rgb([(x / 4) as u8, (y / 2) as u8, 160]))
        .save(home.join("view.png"))
        .unwrap();
    r.control.borrow_mut().browser.refresh();
    crate::view::render(&r.ui, &r.control.borrow().browser);
    r.files().invoke_open(r.row("view.png"));
    let media = r.ui.global::<crate::Media>();
    assert!(media.get_picture_open() && !r.files().get_selecting());
    for _ in 0..50 {
        if media.get_picture().size().width > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
        r.settle();
    }
    assert_eq!(media.get_picture().size().width, 800);
    r.shot("picture");
    assert!(r.files().invoke_back() && !media.get_picture_open());
    media.set_song_title("A song with a fairly long title".into());
    media.set_song_artist("Somebody".into());
    media.set_song_time("1:07".into());
    media.set_song_length("3:45".into());
    media.set_progress(0.3);
    media.set_playing(true);
    media.set_song_open(true);
    r.shot("music");
}
