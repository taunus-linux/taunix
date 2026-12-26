//! Developer: tdt switches, system information, allowed computers. Also decides whether the
//! sidebar shows the Developer entry (polled: the shell turns developer mode on after its popup).
use super::{about::row, refresh as rate, sysinfo};
use crate::report::{report, save_setting, shell};
use crate::{worker, Backend, KeyRow, LauncherApp, SettingsWindow};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::time::Duration;
use taunus_core::form::{self, FormFactor};
use taunus_core::rootdebug::{self, fingerprint};
use taunus_core::{settings::Settings, tdt};
use taunus_i18n::t;

/// What rooted debugging needs in this build (decided when it was built: BUILD_TYPE).
fn root_footer() -> String {
    if taunus_core::DEBUG_BUILD {
        t!("developer.root-debug-footer")
    } else {
        t!("developer.root-footer", rootdebug::MIN_PASSCODE, rootdebug::LIFETIME / 3600)
    }
}

/// For which computer(s), until when.
fn root_info(keys: &[(String, String)]) -> String {
    let Some(a) = rootdebug::state() else { return String::new() };
    let who = match &a.keys[..] {
        [k] => keys
            .iter()
            .find(|(x, _)| x == k)
            .map(|(_, n)| n.clone())
            .filter(|n| !n.is_empty())
            .map(|n| t!("developer.named-computer", n, fingerprint(k)))
            .unwrap_or_else(|| fingerprint(k)),
        ks => t!("developer.computers", ks.len()),
    };
    if a.expires == 0 {
        who
    } else {
        t!(
            "developer.until",
            who,
            taunus_core::time::strftime_at("%H:%M", rootdebug::expiry_wall(a.expires))
        )
    }
}

pub fn refresh(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let s = Settings::load();
    let keys = tdt::keys();
    b.set_developer(s.developer());
    b.set_dev_on(s.developer());
    b.set_dev_root(s.developer() && rootdebug::state().is_some());
    b.set_dev_root_info(root_info(&keys).into());
    b.set_dev_root_footer(root_footer().into());
    b.set_dev_bounds(s.layout_bounds());
    b.set_dev_ldac(s.bluetooth_ldac());
    let i = sysinfo::gather();
    b.set_dev_info(ModelRc::new(VecModel::from(vec![
        row(&t!("developer.system"), &i.system),
        row(&t!("developer.kernel"), &i.kernel),
        row(&t!("developer.memory"), &i.memory),
        row(&t!("developer.uptime"), &i.uptime),
    ])));
    let keys: Vec<KeyRow> = keys
        .into_iter()
        .map(|(key, name)| KeyRow {
            name: if name.is_empty() { t!("developer.computer") } else { name }.into(),
            fingerprint: fingerprint(&key).into(),
            id: key.into(),
        })
        .collect();
    b.set_dev_keys(ModelRc::new(VecModel::from(keys)));
    show_form(ui, s.form_factor_override());
    rate::show(ui);
}

/// The form factor override, and whether a restart would change something.
fn show_form(ui: &SettingsWindow, over: Option<FormFactor>) {
    let b = ui.global::<Backend>();
    b.set_dev_form(match over {
        None => 0,
        Some(FormFactor::Tab) => 1,
        Some(FormFactor::Tv) => 2,
    });
    b.set_dev_form_restart(form::after_restart(over) != form::form_factor());
}

/// Apps that are not Taunus's, with whether they are on the launcher. Only touches the model when
/// it changed.
fn refresh_launcher(ui: &SettingsWindow) {
    let on = Settings::load().launcher_apps();
    let rows: Vec<LauncherApp> = taunus_core::apps::all()
        .into_iter()
        .filter(|a| a.should_show() && !a.is_taunus())
        .map(|a| LauncherApp { on: on.contains(&a.id), id: a.id.into(), name: a.name.into() })
        .collect();
    let b = ui.global::<Backend>();
    let model = b.get_launcher_apps();
    let same = model.row_count() == rows.len()
        && rows
            .iter()
            .enumerate()
            .all(|(i, r)| model.row_data(i).is_some_and(|m| m.id == r.id && m.on == r.on));
    if !same {
        b.set_launcher_apps(ModelRc::new(VecModel::from(rows)));
    }
}

pub fn connect(ui: &SettingsWindow) {
    rate::connect(ui);
    refresh(ui);
    refresh_launcher(ui);
    let weak = ui.as_weak();
    ui.global::<Backend>().on_set_launcher_app(move |id, on| {
        let mut list = Settings::load().launcher_apps();
        list.retain(|a| a.as_str() != id.as_str());
        if on {
            list.push(id.to_string());
        }
        save_setting("launcher_apps", serde_json::json!(list));
        if let Some(ui) = weak.upgrade() {
            refresh_launcher(&ui);
        }
    });
    connect_switches(ui);
    connect_keys(ui);

    // keep the entry, the switches and the key list in step with what the shell changes
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(slint::TimerMode::Repeated, Duration::from_secs(1), move || {
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
    std::mem::forget(timer); // lives as long as the program
}

fn connect_switches(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_set_dev_form(move |i| {
        let over = match i {
            1 => Some(FormFactor::Tab),
            2 => Some(FormFactor::Tv),
            _ => None,
        };
        let saved = report("saving the form factor", Settings::set_form_factor_override(over));
        if let (Some(s), Some(ui)) = (saved, weak.upgrade()) {
            show_form(&ui, s.form_factor_override());
        }
    });
    let weak = ui.as_weak();
    b.on_set_developer_off(move || {
        worker::spawn(|| {
            shell("developer off");
        });
        if let Some(ui) = weak.upgrade() {
            let b = ui.global::<Backend>();
            b.set_developer(false);
            b.set_page(7); // About
        }
    });
    let weak = ui.as_weak();
    b.on_set_dev_root(move |on| {
        worker::spawn(move || {
            shell(if on { "developer root ask" } else { "developer root off" });
        });
        // the switch follows the real state: the shell asks on the device first, taunus-authd
        // decides
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_dev_root(rootdebug::state().is_some());
        }
    });
    // every app watches settings.json and switches its overlay by itself
    b.on_set_dev_bounds(|on| {
        save_setting("layout_bounds", on);
    });
    // taunus-castd restarts WirePlumber with the LDAC decoder (or without)
    b.on_set_dev_ldac(|on| {
        save_setting("bluetooth_ldac", on);
    });
}

/// Removing an allowed computer.
fn connect_keys(ui: &SettingsWindow) {
    let b = ui.global::<Backend>();
    let weak = ui.as_weak();
    b.on_remove_key(move |id| {
        let keys: Vec<_> =
            tdt::keys().into_iter().filter(|(k, _)| k.as_str() != id.as_str()).collect();
        report("saving the allowed computers", tdt::save_keys(&keys));
        // rooted debugging follows the allowed computers
        worker::spawn(|| {
            shell("developer root refresh");
        });
        if let Some(ui) = weak.upgrade() {
            refresh(&ui);
        }
    });
}
