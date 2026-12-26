//! The shell's layer surfaces: one per job, created once at start.
use crate::*;

pub struct Wins {
    pub home: HomeWindow,
    pub stage: StageWindow,
    pub kbd: KeyboardWindow,
    pub pill: PillWindow,
    pub hud: HudWindow,
    pub dialog: DialogWindow,
    pub lock: LockWindow,
    pub blackout: BlackoutWindow,
    pub launch: LaunchWindow,
    pub aod: AodWindow,
    pub auth: AuthWindow,
    /// the code for a phone (companion/cards.rs)
    pub code: CodeWindow,
    pub catcher: CatcherWindow,
    pub privacy: PrivacyWindow,
    pub ring: RingWindow,
    /// progress of a sync from a computer (syncscreen.rs)
    pub sync: SyncWindow,
    pub sync_timer: slint::Timer,
    /// takes the keys for home (keys.rs)
    pub keys: KeysWindow,
    /// the end of the boot screen, until it has faded (boot.rs)
    pub boot: Option<BootWindow>,
}

pub fn layer_spec(layer: LayerKind, anchor: Anchor, namespace: &'static str) -> LayerSpec {
    LayerSpec { layer, anchor, exclusive: -1, namespace, ..Default::default() }
}

pub fn make<T>(spec: LayerSpec, f: impl FnOnce() -> Result<T, slint::PlatformError>) -> T {
    taunus_wl::with_layer(spec, f).unwrap_or_else(|e| panic!("taunus-shell: window: {e}"))
}

pub fn layer_of(w: &slint::Window) -> Option<Rc<taunus_wl::Layer>> {
    taunus_wl::layer(w)
}

pub fn input(w: &slint::Window, rects: Option<&[(i32, i32, i32, i32)]>) {
    if let Some(l) = layer_of(w) {
        l.set_input_region(rects);
    }
}

/// Unmap and map a surface again: a freshly mapped layer surface lands on top of its layer.
pub fn raise(w: &slint::Window) {
    if w.is_visible() {
        let _ = w.hide();
        let _ = w.show();
    }
}

pub fn create_windows(boot: Option<BootWindow>) -> Wins {
    let all = Anchor::all();
    let home = make(layer_spec(LayerKind::Background, all, "taunus-home"), HomeWindow::new);
    home.set_debug_build(taunus_core::DEBUG_BUILD);
    // the stage and the keyboard sit on the top layer: every overlay (pill, banner, lock, system
    // bar) stays above them without restacking
    let stage = make(layer_spec(LayerKind::Top, all, "taunus-stage"), StageWindow::new);
    let kbd = make(layer_spec(LayerKind::Top, all, "taunus-keyboard"), KeyboardWindow::new);
    let pill = make(
        LayerSpec {
            size: PILL_ZONE,
            exclusive: 0,
            ..layer_spec(LayerKind::Overlay, Anchor::BOTTOM, "taunus-pill")
        },
        PillWindow::new,
    );
    let hud = make(
        LayerSpec {
            size: (0, 300),
            ..layer_spec(
                LayerKind::Overlay,
                Anchor::TOP | Anchor::LEFT | Anchor::RIGHT,
                "taunus-hud",
            )
        },
        HudWindow::new,
    );
    let dialog = make(layer_spec(LayerKind::Overlay, all, "taunus-dialog"), DialogWindow::new);
    // keyboard: exclusive only while locked (labwc gives an unmapped exclusive surface the focus
    // too)
    let lock = make(layer_spec(LayerKind::Overlay, all, "taunus-lock"), LockWindow::new);
    lock.set_debug_build(taunus_core::DEBUG_BUILD);
    let blackout =
        make(layer_spec(LayerKind::Overlay, all, "taunus-blackout"), BlackoutWindow::new);
    let auth = make(layer_spec(LayerKind::Overlay, all, "taunus-auth"), AuthWindow::new);
    let code = make(
        LayerSpec {
            size: (460, 640),
            ..layer_spec(LayerKind::Overlay, Anchor::empty(), "taunus-code")
        },
        CodeWindow::new,
    );
    let aod = make(layer_spec(LayerKind::Overlay, all, "taunus-aod"), AodWindow::new);
    let launch = make(layer_spec(LayerKind::Top, all, "taunus-launch"), LaunchWindow::new);
    let catcher =
        make(layer_spec(LayerKind::Overlay, all, "taunus-privacy-dismiss"), CatcherWindow::new);
    let ring = make(layer_spec(LayerKind::Overlay, all, "taunus-ring"), RingWindow::new);
    let sync = make(layer_spec(LayerKind::Overlay, all, "taunus-sync"), SyncWindow::new);
    let keys = make(
        LayerSpec {
            size: (1, 1),
            ..layer_spec(LayerKind::Top, Anchor::TOP | Anchor::LEFT, "taunus-keys")
        },
        KeysWindow::new,
    );
    let privacy = make(
        // placed for its mode (corner pill / experimental system bar) in setup_privacy
        LayerSpec {
            size: (privacy::window_width(130.0), privacy::corner_height(40.0)),
            exclusive: 0,
            ..layer_spec(LayerKind::Overlay, Anchor::TOP | Anchor::RIGHT, "taunus-privacy")
        },
        PrivacyWindow::new,
    );
    // names as in `tdt layout`
    taunus_devtools::register("home", &home);
    taunus_devtools::register("stage", &stage);
    taunus_devtools::register("keyboard", &kbd);
    taunus_devtools::register("pill", &pill);
    taunus_devtools::register("hud", &hud);
    taunus_devtools::register("dialog", &dialog);
    taunus_devtools::register("lock", &lock);
    taunus_devtools::register("blackout", &blackout);
    taunus_devtools::register("aod", &aod);
    taunus_devtools::register("launch", &launch);
    taunus_devtools::register("auth", &auth);
    taunus_devtools::register("code", &code);
    taunus_devtools::register("privacy-dismiss", &catcher);
    taunus_devtools::register("privacy", &privacy);
    taunus_devtools::register("ring", &ring);
    taunus_devtools::register("sync", &sync);
    if let Some(b) = &boot {
        boot::on_top(b);
        taunus_devtools::register("boot", b);
    }
    Wins {
        home,
        stage,
        kbd,
        pill,
        hud,
        dialog,
        lock,
        blackout,
        launch,
        aod,
        auth,
        code,
        catcher,
        privacy,
        ring,
        sync,
        sync_timer: Default::default(),
        keys,
        boot,
    }
}

/// Colours, wallpaper and text size go into every window (Slint globals are per window).
macro_rules! each_theme {
    ($w:expr, |$t:ident| $body:expr) => {{
        let w = &$w;
        {
            let $t = w.home.global::<Theme>();
            $body;
        }
        {
            let $t = w.stage.global::<Theme>();
            $body;
        }
        {
            let $t = w.kbd.global::<Theme>();
            $body;
        }
        {
            let $t = w.pill.global::<Theme>();
            $body;
        }
        {
            let $t = w.hud.global::<Theme>();
            $body;
        }
        {
            let $t = w.dialog.global::<Theme>();
            $body;
        }
        {
            let $t = w.lock.global::<Theme>();
            $body;
        }
        {
            let $t = w.privacy.global::<Theme>();
            $body;
        }
        {
            let $t = w.ring.global::<Theme>();
            $body;
        }
        {
            let $t = w.aod.global::<Theme>();
            $body;
        }
        {
            let $t = w.launch.global::<Theme>();
            $body;
        }
        {
            let $t = w.auth.global::<Theme>();
            $body;
        }
        {
            let $t = w.code.global::<Theme>();
            $body;
        }
        {
            let $t = w.sync.global::<Theme>();
            $body;
        }
    }};
}
