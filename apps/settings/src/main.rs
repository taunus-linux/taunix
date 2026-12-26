//! taunus-settings: the Settings app, and (started as `taunus-setup`, or with --setup) the
//! first-boot Setup. One window (Slint, winit backend); the `.slint` files in `ui/` only describe
//! the look and talk to the system through the `Backend` global, which `pages/*.rs` implement.
//!
//!   taunus-settings [page]    open Settings (on a page: wifi bt display sound keyboard security
//!                             power about developer accounts casting location assistant phones);
//!                             `accounts add`: choosing the kind of account to add, and back to the
//!                             app that asked when it is done
//!   taunus-setup --if-needed  only the Setup steps this user has not seen yet; exits at once if
//!                             there are none
//!   taunus-setup --all        every step again (Settings > About > Set up again)
taunus_i18n::load!();
use slint::ComponentHandle;
use taunus_core::{settings::Settings, SETTINGS_APP_ID, SETUP_APP_ID};
use taunus_theme::Look;

mod instance;
mod pages;
mod report;
mod setup;
mod setup_phone;
#[cfg(feature = "shot")]
mod shot;
#[cfg(all(test, feature = "shot"))]
mod uitest;
mod worker;

slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(feature = "shot")]
    if args.get(1).map(String::as_str) == Some("--shot-setup") {
        return shot::setup(args.get(2).map(String::as_str).unwrap_or("/tmp/setup-shots"));
    }
    let as_setup =
        args[0].rsplit('/').next() == Some("taunus-setup") || args.iter().any(|a| a == "--setup");
    // non-dumpable: other programs cannot read this process's memory or trace it. The auth service
    // takes passcode changes only from a Settings that is (see taunus-authd)
    unsafe { libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0) };
    eprintln!("taunus-settings: {} build", taunus_core::build_type());
    if as_setup {
        run_setup(&args)
    } else {
        run_settings(&args[1..].join(" "))
    }
}

/// Saves the page; reached from the terminate handler through the event loop.
type SaveHook = std::cell::RefCell<Option<Box<dyn Fn()>>>;

thread_local! {
    static SAVE: SaveHook = const { std::cell::RefCell::new(None) };
}

fn run_settings(page: &str) -> Result<(), Box<dyn std::error::Error>> {
    // before any thread: SIGTERM waits for the handler below (saves the page)
    taunus_core::lifecycle::block_terminate();
    let rx = match instance::claim(page) {
        instance::Claim::Handed => return Ok(()),
        instance::Claim::Mine(rx) => rx,
    };
    // ended in the background by the shell: back on the page it was on
    let saved = taunus_core::lifecycle::load_state("settings");
    let restored = saved.as_ref().and_then(|v| v["page"].as_str()).unwrap_or("").to_string();
    let page = if page.is_empty() && taunus_core::lifecycle::restoring() {
        restored.as_str()
    } else {
        page
    };
    let ui = SettingsWindow::new()?;
    taunus_theme::follow_language();
    // needs the platform context, which the first window creates; must come before the window is
    // shown
    slint::set_xdg_app_id(SETTINGS_APP_ID)?;
    taunus_theme::attach!(ui);
    pages::connect(&ui);
    open_page(&ui, page);
    // the page is all the state Settings has (everything else is saved as soon as it changes)
    taunus_core::lifecycle::on_terminate(|| {
        let _ = slint::invoke_from_event_loop(|| {
            SAVE.with(|f| f.borrow().as_ref().map(|f| f()));
            taunus_core::lifecycle::exit();
        });
    });
    let _saver = keep_page(&ui, restored);
    load_look(&ui);
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-settings");

    listen(&ui, rx);
    ui.run()?;
    Ok(())
}

/// Saves the page every other second and when the shell ends Settings. The timer runs while kept.
fn keep_page(ui: &SettingsWindow, restored: String) -> slint::Timer {
    let weak = ui.as_weak();
    let last = std::cell::Cell::new(restored);
    let save = move || {
        if let Some(ui) = weak.upgrade() {
            let name = instance::page_name(ui.global::<Backend>().get_page());
            if name != last.take() {
                taunus_core::lifecycle::save_state(
                    "settings",
                    &serde_json::json!({ "page": name }),
                );
            }
            last.set(name.to_string());
        }
    };
    let saver = slint::Timer::default();
    SAVE.with(|f| *f.borrow_mut() = Some(Box::new(save)));
    saver.start(slint::TimerMode::Repeated, std::time::Duration::from_secs(2), || {
        SAVE.with(|f| f.borrow().as_ref().map(|f| f()));
    });
    saver
}

/// A second `taunus-settings <page>` lands here.
fn listen(ui: &SettingsWindow, rx: std::sync::mpsc::Receiver<instance::Msg>) {
    let weak = ui.as_weak();
    std::thread::spawn(move || {
        for msg in rx {
            match msg {
                instance::Msg::Page(page) => {
                    let _ = weak.upgrade_in_event_loop(move |ui| open_page(&ui, &page));
                }
                instance::Msg::Volume(v, reply) => {
                    let _ = weak.upgrade_in_event_loop(move |ui| {
                        let b = ui.global::<Backend>();
                        let shown = b.get_page() == instance::page_number("sound").unwrap_or(-1);
                        if shown {
                            b.set_volume(v);
                        }
                        let _ = reply.send(shown);
                    });
                }
            }
        }
    });
}

fn run_setup(args: &[String]) -> Result<(), Box<dyn std::error::Error>> {
    let everything = args.iter().any(|a| a == "--all");
    let seen = Settings::load().get("setup_seen").cloned();
    let steps = setup::pending(seen.as_ref(), everything);
    if steps.is_empty() {
        return Ok(());
    }
    // started with the session: let the shell come up first (it draws the backdrop and runs the
    // keyboard)
    for _ in 0..100 {
        if taunus_core::paths::control_socket().exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    let ui = SettingsWindow::new()?;
    taunus_theme::follow_language();
    slint::set_xdg_app_id(SETUP_APP_ID)?;
    taunus_theme::attach!(ui, back = || {}); // Setup has to be finished
    pages::connect(&ui);
    setup::start(&ui, steps, setup::first_run(seen.as_ref(), everything));
    load_look(&ui);
    taunus_devtools::register("main", &ui);
    taunus_devtools::serve("taunus-setup");
    ui.run()?;
    Ok(())
}

/// Select a page by name (empty or unknown = leave as it is).
fn open_page(ui: &SettingsWindow, name: &str) {
    let (page, view) = name.trim().split_once(' ').unwrap_or((name.trim(), ""));
    if let Some(p) = instance::page_number(page) {
        let b = ui.global::<Backend>();
        b.set_page(p);
        b.invoke_page_opened(p);
        if page == "accounts" {
            pages::open_accounts(ui, view == "add");
        }
    }
    let _ = ui.show(); // raise (the shell activates the window)
}

/// Blend the colours to a wallpaper's (`taunus_wallpaper::scheme_of`, off the UI thread).
pub fn fade_colours(ui: &SettingsWindow, scheme: taunus_wallpaper::Scheme) {
    let weak = ui.as_weak();
    taunus_theme::fade::fade_scheme(scheme, move |s| {
        if let Some(ui) = weak.upgrade() {
            taunus_theme::apply_colours!(ui.global::<Theme>(), s);
        }
    });
}

/// Colours, wallpaper and text size of the system into this window's Theme (rendering happens
/// off-thread).
pub fn load_look(ui: &SettingsWindow) {
    let weak = ui.as_weak();
    worker::spawn(move || {
        let look = report::report("loading the look", Look::current((1280, 800)));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            if let Some(look) = look {
                taunus_theme::apply!(ui.global::<Theme>(), &look);
                // later changes blend from here
                let scheme = look.scheme.clone();
                taunus_theme::fade::fade_scheme(scheme, |_| {});
            }
        });
    });
}
