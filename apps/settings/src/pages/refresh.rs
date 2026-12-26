//! Developer › Experimental features: the display refresh rate. Greyed out unless the device
//! profile has [display.refresh]. Not stored: a restart brings the normal rate back.
use crate::{worker, Backend, SettingsWindow};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use taunus_device::Refresh;
use taunus_i18n::t;
use taunus_system::refresh;

/// Requests on their way: until they are through, the slider shows what was picked.
static BUSY: AtomicUsize = AtomicUsize::new(0);
/// The rate the slider was last set to (0: set it again). The poll leaves a finger on the slider
/// alone.
static SHOWN: AtomicU32 = AtomicU32::new(0);

fn profile() -> Option<&'static Refresh> {
    taunus_device::get().ok()?.display.refresh.as_ref()
}

/// Fill the slider's choices; true when they were not there yet.
fn fill(b: &Backend, rates: &[u32]) -> bool {
    let new = b.get_dev_refresh_names().row_count() != rates.len();
    if new {
        let names: Vec<SharedString> = rates.iter().map(|hz| t!("refresh.hz", hz).into()).collect();
        b.set_dev_refresh_names(ModelRc::new(VecModel::from(names)));
    }
    new
}

pub fn show(ui: &SettingsWindow) {
    if BUSY.load(Ordering::SeqCst) > 0 {
        return;
    }
    let b = ui.global::<Backend>();
    let supported = profile();
    b.set_dev_refresh_supported(supported.is_some());
    let Some(r) = supported else {
        fill(&b, &refresh::STEPS);
        b.set_dev_refresh_step(refresh::STEPS.len() as i32 - 1);
        return;
    };
    let rates = refresh::choices(r);
    let new = fill(&b, &rates);
    // unreadable: the normal rate
    let now = refresh::current(r).unwrap_or(r.max);
    if SHOWN.swap(now, Ordering::SeqCst) == now && !new {
        return;
    }
    // a rate set from elsewhere (a shell) shows as the choice nearest to it
    let step =
        rates.iter().enumerate().min_by_key(|(_, hz)| hz.abs_diff(now)).map_or(0, |(i, _)| i);
    b.set_dev_refresh_step(step as i32);
}

pub fn connect(ui: &SettingsWindow) {
    ui.global::<Backend>().on_set_dev_refresh(move |step| {
        let Some(r) = profile() else { return };
        let Some(&hz) = refresh::choices(r).get(step.max(0) as usize) else { return };
        BUSY.fetch_add(1, Ordering::SeqCst);
        worker::spawn(move || {
            if let Err(e) = refresh::ask(hz) {
                eprintln!("refresh rate {hz} Hz: {e}");
            }
            // the poll then shows the rate the kernel really has
            SHOWN.store(0, Ordering::SeqCst);
            BUSY.fetch_sub(1, Ordering::SeqCst);
        });
    });
}
