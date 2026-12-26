//! The wallpaper picture page: tiles by touch and by keys.
use super::*;
use crate::PictureTile;
use slint::platform::Key;

fn open(r: &Rig) -> Rc<RefCell<Vec<i32>>> {
    let b = r.ui.global::<Backend>();
    let picked: Rc<RefCell<Vec<i32>>> = Rc::default();
    let p = picked.clone();
    b.on_toggle_picture(move |i| p.borrow_mut().push(i));
    let tile = |i: usize, c: [u8; 3]| {
        let pixels = slint::SharedPixelBuffer::clone_from_slice(&c.repeat(240 * 150), 240, 150);
        PictureTile {
            name: format!("{i}.jpg").into(),
            thumb: slint::Image::from_rgb8(pixels),
            marked: i == 1,
        }
    };
    let colours = [
        [150, 60, 50],
        [40, 110, 90],
        [60, 70, 150],
        [150, 120, 40],
        [90, 50, 120],
        [30, 100, 140],
    ];
    let tiles: Vec<_> = colours.iter().enumerate().map(|(i, c)| tile(i, *c)).collect();
    b.set_pictures(slint::ModelRc::new(slint::VecModel::from(tiles)));
    b.set_every_hours(1);
    b.set_wallpaper_mode(2);
    b.set_picture_count(6);
    picked
}

#[test]
fn picture_tiles_are_reached_by_keys_and_back_leaves() {
    for tv in [false, true] {
        let r = rig_as(tv);
        let picked = open(&r);
        let b = r.ui.global::<Backend>();
        b.set_page(0);
        if !tv {
            r.press(Key::DownArrow);
        }
        r.down_to("Display");
        r.press(Key::RightArrow);
        r.down_to("Choose pictures");
        r.press(Key::Return);
        assert_eq!(b.get_display_view(), "pictures", "tv {tv}");
        r.wait(500);
        r.shot("pictures");
        for _ in 0..12 {
            if r.focus().ends_with(".jpg") {
                break;
            }
            r.press(Key::DownArrow);
        }
        let first = r.focus();
        assert!(first.ends_with(".jpg"), "tv {tv}: never reached a picture, focus on {first:?}");
        r.press(Key::Return);
        assert_eq!(picked.borrow().len(), 1, "tv {tv}");
        r.press(Key::Escape);
        assert_eq!(b.get_display_view(), "", "tv {tv}: Back leaves the page");
        assert_eq!(r.focus(), "Choose pictures", "tv {tv}: on the row that opened it");
    }
}
