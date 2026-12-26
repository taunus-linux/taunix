//! About: device facts; five taps on the name offer developer mode; "Set up again".
use super::sysinfo;
use crate::report::{report, shell};
use crate::{worker, Backend, InfoRow, SettingsWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::cell::Cell;
use std::time::{Duration, Instant};
use taunus_core::settings::Settings;
use taunus_i18n::{t, tn};

const TAPS: u32 = 5;
/// Taps further apart than this start counting again.
const WINDOW: Duration = Duration::from_secs(2);

pub fn row(label: &str, value: &str) -> InfoRow {
    InfoRow { label: label.into(), value: value.into(), ..Default::default() }
}

fn rows(i: &sysinfo::Info) -> Vec<InfoRow> {
    // BUILD_TYPE of cargo xtask, compiled in
    let build =
        if taunus_core::DEBUG_BUILD { t!("about.debug-build") } else { t!("about.release-build") };
    vec![
        row(&t!("about.device"), &i.device),
        InfoRow { is_device_name: true, ..row(&t!("about.name"), &i.name) },
        row(&t!("about.storage"), &i.storage),
        row(&t!("about.ip"), &i.ip),
        row(&t!("about.build"), &build),
    ]
}

/// Refreshed whenever the page is opened (storage and IP change).
pub fn refresh(ui: &SettingsWindow) {
    ui.global::<Backend>().set_about(ModelRc::new(VecModel::from(rows(&sysinfo::gather()))));
}

pub fn connect(ui: &SettingsWindow) {
    refresh(ui);
    let b = ui.global::<Backend>();
    let taps = Cell::new((0u32, Instant::now() - WINDOW));
    let weak = ui.as_weak();
    b.on_about_name_tap(move || {
        let Some(ui) = weak.upgrade() else { return };
        let (n, last) = taps.get();
        let n = if last.elapsed() < WINDOW { n + 1 } else { 1 };
        taps.set((n, Instant::now()));
        let hint = if Settings::load().developer() {
            t!("about.dev-on")
        } else if n >= TAPS {
            taps.set((0, Instant::now()));
            worker::spawn(|| {
                // the shell asks for confirmation on the device and starts tdtd
                shell("developer ask");
            });
            String::new()
        } else if n >= 2 {
            tn!("about.taps-more", TAPS - n)
        } else {
            String::new()
        };
        ui.global::<Backend>().set_dev_hint(hint.into());
        let weak = ui.as_weak();
        slint::Timer::single_shot(Duration::from_secs(3), move || {
            if let Some(ui) = weak.upgrade() {
                ui.global::<Backend>().set_dev_hint("".into());
            }
        });
    });
    b.on_factory_reset(|| {
        worker::spawn(|| {
            // the shell asks for the passcode and confirmation on the device
            shell("factory-reset");
        });
    });
    b.on_setup_again(|| {
        worker::spawn(|| {
            let setup =
                std::process::Command::new("/usr/local/bin/taunus-setup").arg("--all").spawn();
            report("starting setup", setup);
        });
    });
}
