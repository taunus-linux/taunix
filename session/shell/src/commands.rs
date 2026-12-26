//! Control commands: what each one does. The sockets and the CLI that bring them are in sockets.rs.
mod sockets;
pub use sockets::{client, listen, listen_auth, CLI};

use crate::look::load_wallpaper;
use crate::*;

impl Shell {
    // ---- control commands (socket and CLI)
    pub fn command(&mut self, data: &str) -> String {
        let (cmd, arg) = data.split_once(' ').unwrap_or((data, ""));
        let arg = arg.trim();
        match cmd {
            "ping" => return "pong".into(),
            "state" => {
                let mut out =
                    format!("state {} under {}\n", self.nav.state.name(), self.nav.under.name());
                // tdtd (release builds) refuses commands while the device is locked
                out += &format!("lock {}\n", if self.lock.locked { "locked" } else { "unlocked" });
                for h in self.ordered() {
                    let t = &self.tops[&h];
                    out += &format!("window {} {:?} {:?}\n", t.app_id, t.states, t.title);
                }
                eprint!("taunus-shell: {out}");
                return out;
            }
            "sim" => {
                let (what, hold) = arg.split_once(' ').unwrap_or((arg, "0"));
                self.simulate(what, hold.parse().unwrap_or(0.0));
            }
            "settings" => {
                self.note_opener();
                self.open_settings(arg)
            }
            "textsize" => {
                if let Ok(n) = arg.parse::<usize>() {
                    self.apply_text_step(n);
                }
            }
            "hud" => {
                let ic = self.w.hud.global::<Icon>();
                match arg {
                    "volume" => {
                        self.hud_show(ic.get_volume_up(), &t!("overlays.volume"), "54%", Some(0.54))
                    }
                    "long" => self.hud_show(
                        ic.get_visibility_off(),
                        &t!("shell.mic-camera-off"),
                        &t!("shell.nothing-hear"),
                        None,
                    ),
                    _ => {
                        let s = t!("shell.stays-for", Settings::load().hud_seconds());
                        self.hud_show(ic.get_info(), &t!("shell.info-banner"), &s, None)
                    }
                }
            }
            "bar" => match arg {
                "on" | "off" => self.privacy_set_bar(arg == "on"),
                _ => self.privacy_set_side(arg),
            },
            "media" => self.media_test(arg),
            "animations" => self.apply_animations(arg != "off"),
            "font" => self.apply_font(),
            "nav" => self.set_nav_home_button(arg == "home"),
            "privacy" => {
                if arg == "toggle" {
                    let open = !self.privacy.open;
                    self.privacy_expand(open);
                } else {
                    self.privacy_set_sim(arg.strip_prefix("sim").unwrap_or(arg).trim());
                }
            }
            "lock" => self.lock_now(),
            "screenoff" => self.screen_off(),
            "sync" => self.sync_screen(arg),
            "power" => self.power_ask(arg),
            "ring" => self.ring_show(arg),
            "ring-end" => self.ring_hide(),
            "developer" => match arg {
                "ask" if !Settings::load().developer() => self.ask(overlays::Ask::Developer),
                "off" => self.set_developer(false),
                "root ask" => self.developer_root_ask(),
                "root off" => Self::root_off(),
                "root refresh" => self.developer_root_refresh(),
                _ => {}
            },
            // the Setup app starts its last fade: the home screen's wallpaper is ready behind it
            "setup-ending" => self.w.home.set_setup_ending(true),
            "passcode-changed" => {
                self.pc.forget();
                self.flow_passcode_changed();
            }
            // Settings › About › Factory reset: an "are you sure", then the passcode (overlays.rs,
            // applock.rs)
            "factory-reset" => self.factory_reset_begin(),
            "update" => self.ask(overlays::Ask::Update { wipe: arg == "wipe" }),
            "kbd" | "keyboard" => match arg {
                "show" => self.kbd_show(),
                "hide" => self.kbd_hide(),
                "toggle" => self.kbd_toggle(),
                _ => {}
            },
            "kstate" => {
                let s = self.kbd_state();
                eprintln!("taunus-shell: {s}");
                return s;
            }
            "ktouch" => {
                let a: Vec<&str> = arg.split_whitespace().collect();
                if let [kind, id, x, y] = a[..] {
                    let id: i32 = id
                        .parse()
                        .unwrap_or_else(|_| id.bytes().map(|b| b as i32).sum::<i32>() + 1000);
                    let (x, y) = (x.parse().unwrap_or(0.0), y.parse().unwrap_or(0.0));
                    let t = match kind {
                        "down" => Some(taunus_wl::Touch::Down { id, x, y }),
                        "move" => Some(taunus_wl::Touch::Move { id, x, y }),
                        "up" => {
                            self.kbd_touch(taunus_wl::Touch::Move { id, x, y });
                            Some(taunus_wl::Touch::Up { id })
                        }
                        _ => None,
                    };
                    if let Some(t) = t {
                        self.kbd_touch(t);
                    }
                }
            }
            "tdtauth" => {
                let (key, peer) = arg.split_once(' ').unwrap_or((arg, ""));
                self.tdt_auth_request(key, peer);
            }
            "fps" => self.w.home.set_show_fps(arg == "on"),
            "wallpaper" if arg == "new" => load_wallpaper(true),
            // Settings changed what the wallpaper is
            "wallpaper" if arg == "reload" => load_wallpaper(false),
            "open" => {
                self.note_opener();
                self.open_app_id(arg)
            }
            "key" => self.system_key(arg),
            "back" => self.back_key(),
            "vkey" => self.virtual_key(arg),
            "home" if !self.in_setup() => self.go_home(false),
            "recents" if !self.in_setup() => self.show_recents(),
            _ => {
                eprintln!("taunus-shell: unknown command {data:?}");
                return "unknown command\n".into();
            }
        }
        String::new()
    }
}
