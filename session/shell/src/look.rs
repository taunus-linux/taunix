//! Colours, wallpaper, fonts, text size and animations of every surface.
use crate::*;

impl Shell {
    // ---- look
    pub(super) fn apply_text_step(&mut self, step: usize) {
        let Some(&(_, scale)) = taunus_core::settings::TEXT_STEPS.get(step) else { return };
        if let Err(e) = taunus_core::settings::write_text_files(step) {
            eprintln!("taunus-shell: text size files: {e}");
        }
        each_theme!(self.w, |t| taunus_theme::apply_text_scale!(t, scale));
        self.privacy_measure();
        self.privacy_render();
    }

    /// The font chosen in settings.json (Settings > Display), here and in the GTK/foot files.
    pub(super) fn apply_font(&mut self) {
        let s = Settings::load();
        let font = s.font();
        crate::report::check(
            "text size files",
            taunus_core::settings::write_text_files(s.text_step()),
        );
        each_theme!(self.w, |t| taunus_theme::apply_font!(t, font));
        self.privacy_measure();
        self.privacy_render();
    }

    pub(super) fn apply_animations(&mut self, on: bool) {
        self.animations = on;
        each_theme!(self.w, |t| taunus_theme::apply_animations!(t, on));
    }

    /// Colours blend to the look's scheme; its wallpaper (if it has one) cross-fades in.
    pub(super) fn set_look(&mut self, look: &Look) {
        self.boot.look.get_or_insert_with(Instant::now);
        let scale = look.text_scale;
        let anims = look.animations;
        let font = look.font;
        self.animations = anims;
        each_theme!(self.w, |t| {
            taunus_theme::apply_text_scale!(t, scale);
            taunus_theme::apply_animations!(t, anims);
            taunus_theme::apply_font!(t, font);
        });
        self.privacy_measure();
        taunus_theme::fade::fade_scheme(look.scheme.clone(), |s| {
            let s = s.clone();
            with(move |sh| {
                sh.surface_color = Look::color(s.surface);
                each_theme!(sh.w, |t| taunus_theme::apply_colours!(t, &s));
                sh.privacy_render();
            });
        });
        let Some((sharp, blur)) = look.images() else { return };
        // nothing shown yet (startup): no fade
        let had = self.w.home.global::<Theme>().get_wallpaper().size().width > 0;
        each_theme!(self.w, |t| {
            if had {
                t.set_wallpaper_old(t.get_wallpaper());
                t.set_wallpaper_blur_old(t.get_wallpaper_blur());
                t.set_wallpaper_fade(0.0);
            }
            t.set_wallpaper_text_dim(look.text_dim);
            t.set_wallpaper(sharp.clone());
            t.set_wallpaper_blur(blur.clone());
        });
        if had {
            taunus_theme::fade::tween("wallpaper", taunus_theme::fade::WALLPAPER, |p| {
                with(|sh| {
                    each_theme!(sh.w, |t| {
                        t.set_wallpaper_fade(p);
                        if p >= 1.0 {
                            // the previous images are not needed any more
                            t.set_wallpaper_old(Default::default());
                            t.set_wallpaper_blur_old(Default::default());
                        }
                    });
                });
            });
        }
    }
}

/// the wallpaper asked for last: a render overtaken by a newer one is dropped
static LATEST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(u64::MAX);

/// Once a minute: the next picture when its turn has come; pictures added to or taken from the
/// Backgrounds folder show without being asked for.
pub(super) fn follow_backgrounds() {
    wp::rotate_if_due();
    let shown = LATEST.load(std::sync::atomic::Ordering::SeqCst);
    if shown != u64::MAX && wp::current_seed() != shown {
        load_wallpaper(false);
    }
}

/// Render (or take from the cache) the wallpaper off the UI thread, then recolour everything. A new
/// one: its colours are known at once (they come from the seed), so the UI recolours first and the
/// image fades in when it is rendered.
pub(super) fn load_wallpaper(new: bool) {
    use std::sync::atomic::Ordering;
    let (w, h) = taunus_wl::screen_size().unwrap_or((1280, 800));
    std::thread::spawn(move || {
        let seed = if new { wp::new_seed() } else { wp::current_seed() };
        LATEST.store(seed, Ordering::SeqCst);
        // a picture's colours come from the picture: decoding it twice for a head start is not
        // worth it
        if new && seed & wp::PICTURE == 0 {
            let look = Look::colours(seed);
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| sh.set_look(&look));
            });
        }
        let t = Instant::now();
        match Look::for_seed(seed, (w as usize, h as usize)) {
            Ok(_) if LATEST.load(Ordering::SeqCst) != seed => {}
            Ok(look) => {
                eprintln!("taunus-shell: wallpaper {seed} in {} ms", t.elapsed().as_millis());
                wp::prune_later(seed);
                let _ = slint::invoke_from_event_loop(move || {
                    with(|sh| sh.set_look(&look));
                });
            }
            Err(e) => eprintln!("taunus-shell: wallpaper {seed}: {e}"),
        }
    });
}
