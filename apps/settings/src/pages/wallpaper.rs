//! The wallpaper rows of Settings and Setup, and the page that picks the pictures and how often
//! they change. The choice is stored here; the shell draws it ("wallpaper reload" / "wallpaper
//! new") and moves on when it is time.
use crate::report::{report, save_settings, shell};
use crate::{worker, Backend, PictureTile, SettingsWindow};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use taunus_core::settings::Settings;
use taunus_wallpaper as wp;

type Window = slint::Weak<SettingsWindow>;

pub fn setup(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let s = Settings::load();
    b.set_picture_count(wp::pictures().len() as i32);
    b.set_pictures_marked(wp::marked_names(&s).len() as i32);
    let every = wp::change_every(&s);
    b.set_every_days((every / 1440).min(30) as i32);
    b.set_every_hours((every / 60 % 24) as i32);
    b.set_every_minutes((every % 60) as i32);

    let weak = ui.as_weak();
    b.on_pictures_opened(move || open(&weak));
    let weak = ui.as_weak();
    b.on_set_collection(move |c| set_collection(&weak, c.as_str()));
    let weak = ui.as_weak();
    b.on_toggle_picture(move |i| toggle(&weak, i as usize));
    let weak = ui.as_weak();
    b.on_set_interval(move || {
        let Some(ui) = weak.upgrade() else { return };
        let b = ui.global::<Backend>();
        let every = b.get_every_days() * 1440 + b.get_every_hours() * 60 + b.get_every_minutes();
        // counted from now
        save([("wallpaper_every", every.into()), ("wallpaper_since", wp::now_minute().into())]);
    });
    let weak = ui.as_weak();
    b.on_new_wallpaper(move || new_wallpaper(&weak));
}

fn save<const N: usize>(values: [(&str, serde_json::Value); N]) {
    save_settings(values.map(|(k, v)| (k.to_string(), v)));
}

/// The shell draws what is chosen now, and this window takes its colours.
fn reload(ui: &Window) {
    let ui = ui.clone();
    worker::spawn(move || {
        shell("wallpaper reload");
        follow_colours(&ui, wp::current_seed());
    });
}

pub fn set_mode(weak: &Window, mode: i32) {
    if let Some(ui) = weak.upgrade() {
        ui.global::<Backend>().set_picture_count(wp::pictures().len() as i32);
    }
    save([("wallpaper_mode", mode.into()), ("wallpaper_since", wp::now_minute().into())]);
    reload(weak);
}

/// The picture page: the names at once, the thumbnails as they are made (a large photo takes a
/// moment).
fn open(weak: &Window) {
    let Some(ui) = weak.upgrade() else { return };
    let b = ui.global::<Backend>();
    let s = Settings::load();
    let marked = wp::marked_names(&s);
    let paths = wp::pictures();
    let name = |p: &std::path::Path| {
        p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    };
    let tiles: Vec<PictureTile> = paths
        .iter()
        .map(|p| PictureTile {
            name: name(p).into(),
            thumb: Default::default(),
            marked: marked.contains(&name(p)),
        })
        .collect();
    b.set_collections(ModelRc::new(VecModel::from(
        std::iter::once(String::new())
            .chain(taunus_core::paths::background_collections())
            .map(slint::SharedString::from)
            .collect::<Vec<_>>(),
    )));
    b.set_collection(wp::collection(&s).into());
    b.set_picture_count(tiles.len() as i32);
    b.set_pictures_marked(tiles.iter().filter(|t| t.marked).count() as i32);
    b.set_pictures(ModelRc::new(VecModel::from(tiles)));
    let weak = weak.clone();
    worker::spawn(move || {
        for (i, path) in paths.iter().enumerate() {
            let Some(img) = report("thumbnail", wp::thumbnail(path)) else { continue };
            let file = name(path);
            let sent = weak.upgrade_in_event_loop(move |ui| {
                let model = ui.global::<Backend>().get_pictures();
                if let Some(mut tile) = model.row_data(i).filter(|t| t.name == file.as_str()) {
                    let pixels = slint::SharedPixelBuffer::clone_from_slice(
                        &img.rgb,
                        img.w as u32,
                        img.h as u32,
                    );
                    tile.thumb = slint::Image::from_rgb8(pixels);
                    model.set_row_data(i, tile);
                }
            });
            if sent.is_err() {
                break;
            }
        }
    });
}

/// Another collection: its pictures take over, starting with the first.
fn set_collection(weak: &Window, name: &str) {
    save([
        ("wallpaper_collection", name.into()),
        ("wallpaper_pictures", Vec::<String>::new().into()),
        ("wallpaper_picture", "".into()),
        ("wallpaper_since", wp::now_minute().into()),
    ]);
    open(weak);
    reload(weak);
}

/// Mark or unmark a picture. A newly marked one shows at once.
fn toggle(weak: &Window, i: usize) {
    let Some(ui) = weak.upgrade() else { return };
    let b = ui.global::<Backend>();
    let model = b.get_pictures();
    let Some(mut tile) = model.row_data(i) else { return };
    tile.marked = !tile.marked;
    let (file, on) = (tile.name.to_string(), tile.marked);
    model.set_row_data(i, tile);
    let marked: Vec<String> =
        model.iter().filter(|t| t.marked).map(|t| t.name.to_string()).collect();
    b.set_pictures_marked(marked.len() as i32);
    if on {
        save([("wallpaper_picture", file.into())]);
    }
    save([("wallpaper_pictures", marked.into()), ("wallpaper_since", wp::now_minute().into())]);
    reload(weak);
}

/// "New wallpaper" / "Next picture".
fn new_wallpaper(weak: &Window) {
    let Some(ui) = weak.upgrade() else { return };
    ui.global::<Backend>().set_wallpaper_busy(true);
    let weak = ui.as_weak();
    worker::spawn(move || {
        // the shell renders and applies it (and records the new seed); this window follows once
        // that is done colours follow as soon as the seed is chosen; the spinner stays until the
        // image is rendered
        let before = wp::current_seed();
        shell("wallpaper new");
        let mut seed = before;
        for _ in 0..50 {
            seed = wp::current_seed();
            if seed != before {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        follow_colours(&weak, seed);
        if seed != before {
            wait_rendered(seed);
        }
        let _ = weak.upgrade_in_event_loop(|ui| ui.global::<Backend>().set_wallpaper_busy(false));
    });
}

fn wait_rendered(seed: u64) {
    for _ in 0..150 {
        if wp::rendered(seed) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

/// This window takes the colours of wallpaper `seed` (worker thread). A picture's are read from the
/// shell's render, so that the photo is not decoded here as well.
fn follow_colours(ui: &Window, seed: u64) {
    if seed & wp::PICTURE != 0 {
        wait_rendered(seed);
    }
    let scheme = wp::scheme_of(seed);
    let _ = ui.upgrade_in_event_loop(move |ui| crate::fade_colours(&ui, scheme));
}
