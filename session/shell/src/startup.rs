//! Shell start: the state at its beginning and the callbacks of the surfaces.
use crate::*;

impl Shell {
    pub(super) fn new(
        w: Wins,
        proto: Option<Arc<proto::Proto>>,
        size: (f32, f32),
        s: &Settings,
    ) -> Shell {
        Shell {
            nav: Nav::default(),
            stage: stage::Stage::new(),
            pill: stage::Pill::new(),
            kbd: osk::Kbd::new(s),
            hud: overlays::Hud::new(),
            lock: overlays::Lock::default(),
            dialogs: overlays::Dialogs::default(),
            privacy: privacy::Privacy::new(s),
            surface_color: slint::Color::from_rgb_u8(0x1b, 0x1e, 0x23),
            w,
            proto,
            size,
            tops: HashMap::new(),
            counter: 0,
            apps: Vec::new(),
            icons: HashMap::new(),
            thumbs: HashMap::new(),
            thumb_time: HashMap::new(),
            thumb_busy: Default::default(),
            thumb_front: None,
            quiet_until: Instant::now(),
            reconcile: None,
            anim: slint::Timer::default(),
            last_frame: None,
            backlight: hw::Backlight::new(),
            saved_light: None,
            pill_off: false,
            animations: s.animations(),
            tdtd: None,
            _timers: Vec::new(),
            ghosts: Vec::new(),
            ghost_seq: 0,
            bg_since: HashMap::new(),
            ending: Default::default(),
            launched: HashMap::new(),
            lifecycle_timers: Vec::new(),
            voice: voice::Panel::default(),
            media: media::Media::default(),
            companion: Default::default(),
            aod: aod::Aod::new(),
            launch: launch::Launch::new(),
            applock: applock::AppLock::default(),
            pc: passcode_state::Known::default(),
            boot: boot::Boot::default(),
            keys_owner: keys::Owner::None,
            last_home: None,
            opener: None,
        }
    }

    pub(super) fn start(&mut self, s: &Settings) {
        self.apply_start_look(s);
        self.connect_home(s);
        self.setup_surfaces(s);
    }

    fn apply_start_look(&mut self, s: &Settings) {
        let scale = s.text_scale();
        let anims = s.animations();
        let font = s.font();
        each_theme!(self.w, |t| {
            taunus_theme::apply_text_scale!(t, scale);
            taunus_theme::apply_animations!(t, anims);
            taunus_theme::apply_font!(t, font);
        });
        crate::report::check(
            "text size files",
            taunus_core::settings::write_text_files(s.text_step()),
        );
    }

    /// What the home screen asks of the shell.
    fn connect_home(&mut self, s: &Settings) {
        self.w.home.set_show_fps(s.bool("show_fps") || std::env::var_os("TAUNUS_FPS").is_some());
        self.w.home.on_open(|id, x, y, has_icon| {
            let id = id.to_string();
            later(move |sh| sh.open_app_from(&id, Some((x, y, has_icon))))
        });
        self.w.home.on_settings(|x, y| later(move |sh| sh.open_settings_from(Some((x, y)))));
        // double tap on the background: the always-on display, if it is on (else nothing happens)
        self.w.home.on_sleep(|| {
            later(|sh| {
                if sh.nav.state == State::Home
                    && Settings::load().aod().shows_at(taunus_core::time::minute_of_day())
                {
                    sh.screen_off();
                }
            })
        });
        self.w.home.on_power(|what| {
            let what = what.to_string();
            later(move |sh| match what.as_str() {
                "screenoff" => sh.screen_off(),
                other => {
                    // the menu tap was the confirmation
                    let (cmd, arg) = match other {
                        "reboot" => ("reboot", None),
                        // only offered in debug builds; a release shell never acts on it
                        "recovery" if taunus_core::DEBUG_BUILD => ("reboot", Some("recovery")),
                        "recovery" => return,
                        _ => ("poweroff", None),
                    };
                    power::run(cmd, arg);
                }
            })
        });
    }

    /// Wire up and show each surface, and what runs once a second.
    fn setup_surfaces(&mut self, s: &Settings) {
        self.setup_keys();
        remotes::start();
        quickshare::start();
        taunus_quickshare::keep();
        self.setup_stage();
        self.setup_kbd();
        self.setup_overlays();
        self.setup_privacy();
        self.setup_voice();
        self.setup_media();
        self.setup_aod();
        self.setup_launch();
        self.setup_applock();
        self.setup_companion();
        self.w.ring.on_stop(|| later(|sh| sh.ring_answer("stop")));
        self.w.ring.on_snooze(|| later(|sh| sh.ring_answer("snooze")));

        let _ = self.w.home.show();
        // TV: no touch gestures, so no pill (the remote's Home key goes home)
        if taunus_core::form::form_factor() != taunus_core::form::FormFactor::Tv {
            let _ = self.w.pill.show();
        }
        self.update_chrome();
        self.apply_pill_input();
        input(self.w.hud.window(), Some(&[]));
        if s.developer() || taunus_core::DEBUG_BUILD {
            self.start_tdtd();
        }
        let t = slint::Timer::default();
        t.start(slint::TimerMode::Repeated, Duration::from_secs(1), || {
            with(|sh| {
                sh.refresh_thumbs();
                sh.reap();
            });
        });
        self._timers.push(t);
        self.lock_now(); // boot: locked when a passcode is set
    }
}

/// labwc shows its cursor from the start, in the middle of a touch screen. Without a mouse the
/// shell presses the key labwc's rc.xml binds to HideCursor (KEY_F18 = XF86Launch9 in the keymap);
/// a mouse moving brings it back.
pub(super) fn hide_cursor(proto: Option<&proto::Proto>) {
    const KEY_F18: u32 = 188;
    if let Some(p) = proto.filter(|_| !hw::mouse_present()) {
        p.tap(KEY_F18, 0);
        eprintln!("taunus-shell: no mouse: cursor hidden");
    }
}
