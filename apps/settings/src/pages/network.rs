//! Wi-Fi and Bluetooth, over the `taunus-net` worker (iwd / BlueZ on D-Bus). The worker thread
//! reports with events; they are turned into list rows on the UI thread.
use crate::{Backend, NetRow, SettingsWindow};
use slint::{ComponentHandle, ModelRc, VecModel};
use taunus_i18n::t;
use taunus_net::{self as net, Event, Status};

/// 0..3 bars from dBm.
pub fn signal_level(dbm: f32) -> i32 {
    match dbm {
        d if d > -60.0 => 3,
        d if d > -70.0 => 2,
        d if d > -80.0 => 1,
        _ => 0,
    }
}

fn wifi_rows(w: &net::Wifi) -> Vec<NetRow> {
    w.networks
        .iter()
        .map(|n| NetRow {
            id: n.path.as_str().into(),
            title: n.name.as_str().into(),
            subtitle: match n.status {
                Some(s) => status_line(s),
                None if n.known => t!("network.saved"),
                None if n.kind == "open" => t!("network.open"),
                None => String::new(),
            }
            .into(),
            level: signal_level(n.dbm),
            secured: n.kind != "open",
            kind: Default::default(),
            paired: false,
            connected: n.connected,
            busy: n.status == Some(Status::Connecting),
            expanded: n.status.is_some(),
            error: matches!(n.status, Some(Status::WrongPassword | Status::Failed)),
        })
        .collect()
}

fn status_line(s: Status) -> String {
    match s {
        Status::Connecting => t!("network.connecting"),
        Status::Connected => t!("network.connected"),
        Status::WrongPassword => t!("network.wrong-password"),
        Status::Failed => t!("network.failed"),
    }
}

/// BlueZ's icon name (from the device's class or appearance) as one of the row icons (rows.slint).
fn bt_kind(icon: &str) -> &'static str {
    match icon {
        "phone" => "phone",
        "audio-headset" | "audio-headphones" => "headphones",
        "audio-card" | "multimedia-player" => "speaker",
        "computer" => "computer",
        "input-keyboard" => "keyboard",
        "input-mouse" | "input-tablet" => "mouse",
        "input-gaming" => "gamepad",
        "video-display" => "tv",
        "camera-photo" | "camera-video" => "camera",
        "printer" | "scanner" => "printer",
        _ => "",
    }
}

fn bt_rows(b: &net::Bluetooth) -> Vec<NetRow> {
    b.devices
        .iter()
        .map(|d| NetRow {
            id: d.path.as_str().into(),
            title: d.name.as_str().into(),
            subtitle: if d.busy {
                t!("network.working")
            } else if d.connected {
                t!("network.connected")
            } else if d.paired {
                t!("network.paired")
            } else {
                String::new()
            }
            .into(),
            level: 0,
            secured: false,
            kind: bt_kind(&d.icon).into(),
            paired: d.paired,
            connected: d.connected,
            busy: d.busy,
            expanded: false,
            error: false,
        })
        .collect()
}

fn wifi_status(w: &net::Wifi) -> String {
    if !w.available {
        t!("network.no-wifi")
    } else if !w.powered {
        t!("network.wifi-off")
    } else if w.scanning && w.networks.is_empty() {
        t!("network.searching")
    } else if w.connecting {
        t!("network.connecting")
    } else if w.connected.is_some() {
        t!("network.connected")
    } else {
        t!("network.not-connected")
    }
}

fn bt_status(b: &net::Bluetooth) -> String {
    if !b.available {
        t!("network.no-bt")
    } else if !b.powered {
        t!("network.bt-off")
    } else if b.discovering {
        t!("network.searching-devices")
    } else {
        String::new()
    }
}

fn handle(ui: &SettingsWindow, ev: Event) {
    let b = ui.global::<Backend>();
    match ev {
        Event::Wifi(w) => {
            b.set_wifi_available(w.available);
            b.set_wifi_on(w.powered);
            let status = wifi_status(&w);
            b.set_wifi_connected(status == t!("network.connected"));
            b.set_wifi_status(status.into());
            b.set_wifi_rows(ModelRc::new(VecModel::from(wifi_rows(&w))));
        }
        Event::Bluetooth(bt) => {
            b.set_bt_available(bt.available);
            b.set_bt_on(bt.powered);
            b.set_bt_status(bt_status(&bt).into());
            b.set_bt_searching(bt.powered && bt.discovering);
            b.set_bt_visible(bt.visible);
            b.set_bt_rows(ModelRc::new(VecModel::from(bt_rows(&bt))));
        }
        Event::AskPassword(name) => b.set_ask_password(name.unwrap_or_default().into()),
        Event::WifiConnected(_) => {} // the network's row says how it went
        Event::BluetoothDone(Some(err)) => {
            b.set_bt_status(err.rsplit(':').next().unwrap_or("").trim().into())
        }
        Event::BluetoothDone(None) => {}
        Event::AskPair(request) => {
            let request = request.map(|r| (r.name, r.code.unwrap_or_default())).unwrap_or_default();
            b.set_pair_code(request.1.into());
            b.set_pair_name(request.0.into());
        }
    }
}

pub fn connect(ui: &SettingsWindow) -> net::Net {
    let weak = ui.as_weak();
    let handle_net = net::start(move |ev| {
        let weak = weak.clone();
        let _ = weak.upgrade_in_event_loop(move |ui| handle(&ui, ev));
    });
    handle_net.refresh();
    handle_net.wifi_scan();

    let b = ui.global::<Backend>();
    let n = handle_net.clone();
    b.on_set_wifi(move |on| n.wifi_power(on));
    let n = handle_net.clone();
    b.on_wifi_tap(move |path| {
        // a connected network is disconnected by tapping it again
        n.wifi_connect(&path);
    });
    let n = handle_net.clone();
    let weak = ui.as_weak();
    b.on_answer_password(move |pw, ok| {
        n.answer(ok.then(|| pw.to_string()));
        // iwd only reports back (connected / failed) once it tried: close the prompt now
        if let Some(ui) = weak.upgrade() {
            let b = ui.global::<Backend>();
            b.set_ask_password("".into());
            if ok {
                b.set_wifi_connected(false);
                b.set_wifi_status(t!("network.connecting").into());
            }
        }
    });
    let n = handle_net.clone();
    b.on_set_bt(move |on| {
        n.bt_power(on);
        n.bt_discover(on);
    });
    let n = handle_net.clone();
    b.on_bt_tap(move |path| n.bt_toggle(&path));
    let n = handle_net.clone();
    let weak = ui.as_weak();
    b.on_bt_action(move |path, what| {
        if let Some(a) = net::BtAction::parse(&what) {
            n.bt_action(&path, a);
        }
        // done with the options (a forgotten device's row goes away)
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_bt_open("".into());
        }
    });
    let name = taunus_device::get().map(|p| p.name.clone()).unwrap_or_else(|_| "Taunus".into());
    b.set_bt_name(name.as_str().into());
    let n = handle_net.clone();
    b.on_set_bt_visible(move |on| n.bt_visible(on, &name));
    let n = handle_net.clone();
    let weak = ui.as_weak();
    b.on_answer_pair(move |yes| {
        n.answer_pair(yes);
        if let Some(ui) = weak.upgrade() {
            ui.global::<Backend>().set_pair_name("".into());
        }
    });
    handle_net
}

/// Searching, and being visible to others, only while the page is open.
pub fn opened(net: &net::Net, page: i32) {
    if page != 1 {
        net.bt_visible(false, "");
    }
    match page {
        0 => net.wifi_scan(),
        1 => net.bt_discover(true),
        _ => net.bt_discover(false),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_bars() {
        assert_eq!([-40.0, -65.0, -75.0, -90.0].map(signal_level), [3, 2, 1, 0]);
    }

    #[test]
    fn device_kinds() {
        assert_eq!(
            ["phone", "audio-headset", "audio-card", "input-gaming", "modem"].map(bt_kind),
            ["phone", "headphones", "speaker", "gamepad", ""]
        );
    }
}
