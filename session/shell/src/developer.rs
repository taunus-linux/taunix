//! Developer mode (tdt) and rooted debugging: tdtd runs only while developer mode is on.
use crate::*;

/// The USB network (taunus-usb's gadget) has a computer on the other end.
fn usb_link_up() -> bool {
    std::fs::read_to_string("/sys/class/net/usb0/carrier").is_ok_and(|c| c.trim() == "1")
}

impl Shell {
    pub fn own_tdtd(&self) -> Option<u32> {
        let uid = unsafe { libc::getuid() };
        hw::pids_of("tdtd").into_iter().find(|pid| {
            std::fs::read_to_string(format!("/proc/{pid}/status")).ok().and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1)?.parse::<u32>().ok())
            }) == Some(uid)
        })
    }

    pub fn start_tdtd(&mut self) {
        // a daemon that died (killed, crashed) is reaped here, so it can be started again
        if self.tdtd.as_mut().is_some_and(|c| c.try_wait().map(|st| st.is_some()).unwrap_or(true)) {
            self.tdtd = None;
        }
        if self.tdtd.is_some() || !std::path::Path::new("/usr/local/bin/tdtd").exists() {
            return;
        }
        if let Some(pid) = self.own_tdtd() {
            eprintln!("taunus-shell: tdtd already runs ({pid})");
            return;
        }
        let log = std::fs::OpenOptions::new().create(true).append(true).open("/tmp/tdtd.log");
        let mut c = std::process::Command::new("/usr/local/bin/tdtd");
        c.stdin(std::process::Stdio::null());
        if let Ok(f) = log {
            c.stderr(f);
        }
        match c.spawn() {
            Ok(ch) => self.tdtd = Some(ch),
            Err(e) => eprintln!("taunus-shell: tdtd: {e}"),
        }
    }

    pub fn stop_tdtd(&mut self) {
        if let Some(mut c) = self.tdtd.take() {
            let _ = c.kill();
            std::thread::spawn(move || c.wait());
        } else if let Some(pid) = self.own_tdtd() {
            unsafe { libc::kill(pid as i32, libc::SIGTERM) };
        }
    }

    pub fn set_developer(&mut self, on: bool) {
        let saved = Settings::save([("developer".to_string(), serde_json::Value::Bool(on))]);
        crate::report::check("saving developer mode", saved);
        if on {
            self.start_tdtd();
        } else {
            if !taunus_core::DEBUG_BUILD {
                self.stop_tdtd();
            }
            Self::root_off();
        }
        self.privacy_read_dev();
    }

    // ---- rooted debugging (tdt --root): taunus-authd decides, starts and stops tdtd --root
    // (taunus_core::rootdebug). Release builds: one computer, with the passcode; debug builds: a
    // tap, all of them.

    /// Ask taunus-authd off the UI thread; `then` gets its answer on the UI thread.
    pub fn authd(
        line: String,
        then: impl FnOnce(&mut Shell, Result<String, String>) + Send + 'static,
    ) {
        std::thread::spawn(move || {
            let r = taunus_core::attest::service(&line);
            let _ = slint::invoke_from_event_loop(move || {
                with(|sh| then(sh, r));
            });
        });
    }

    pub fn root_off() {
        Self::authd("rootdebug off".into(), |_, r| {
            if r.as_deref() != Ok("ok") {
                eprintln!("taunus-shell: rooted debugging off: {r:?}");
            }
        });
    }

    /// Debug builds: on for every allowed computer, no passcode.
    pub fn root_on_all(&mut self) {
        let keys: Vec<String> =
            tdt::keys().into_iter().map(|(k, _)| k).filter(|k| rootdebug::key_ok(k)).collect();
        if keys.is_empty() {
            self.ask(overlays::Ask::RootInfo(overlays::RootInfo::NoComputer));
            return;
        }
        Self::authd(format!("rootdebug on - {}", keys.join(" ")), |sh, r| match r.as_deref() {
            Ok("ok") => sh.root_done(),
            _ => {
                eprintln!("taunus-shell: rooted debugging: {r:?}");
                sh.ask(overlays::Ask::RootInfo(overlays::RootInfo::Failed));
            }
        });
    }

    pub fn root_done(&mut self) {
        let ic = self.w.hud.global::<Icon>().get_terminal();
        let sub = if !usb_link_up() {
            t!("shell.connect-usb")
        } else if taunus_core::DEBUG_BUILD {
            "tdt --root".to_string()
        } else {
            t!("shell.root-hours", rootdebug::LIFETIME / 3600)
        };
        self.hud_show(ic, &t!("shell.root-on"), &sub, None);
    }

    /// Settings › Developer › Rooted debugging: the question (debug), or computer, then passcode
    /// (release).
    pub fn developer_root_ask(&mut self) {
        if !Settings::load().developer() || self.lock.locked || rootdebug::state().is_some() {
            return;
        }
        if taunus_core::DEBUG_BUILD {
            self.ask(overlays::Ask::DeveloperRoot);
            return;
        }
        if self.pc.digits() < rootdebug::MIN_PASSCODE {
            self.ask(overlays::Ask::RootInfo(overlays::RootInfo::Passcode));
            return;
        }
        let keys: Vec<(String, String)> =
            tdt::keys().into_iter().filter(|(k, _)| rootdebug::key_ok(k)).collect();
        if keys.is_empty() {
            self.ask(overlays::Ask::RootInfo(overlays::RootInfo::NoComputer));
            return;
        }
        self.ask(overlays::Ask::RootPick { keys, at: 0 });
    }

    /// The allowed computers changed: computers no longer allowed lose rooted debugging (release:
    /// it ends when its computer went). Never adds one: the key list is a file the session user can
    /// write.
    pub fn developer_root_refresh(&mut self) {
        let Some(on) = rootdebug::state() else { return };
        let keys: Vec<String> = tdt::keys().into_iter().map(|(k, _)| k).collect();
        let left: Vec<String> = on.keys.iter().filter(|k| keys.contains(k)).cloned().collect();
        if left.len() == on.keys.len() {
            return;
        }
        if left.is_empty() || !taunus_core::DEBUG_BUILD {
            Self::root_off();
        } else {
            Self::authd(format!("rootdebug on - {}", left.join(" ")), |_, r| {
                eprintln!("taunus-shell: rooted debugging computers: {r:?}")
            });
        }
    }

    /// Debug builds: a computer the user just allowed on the device joins rooted debugging that is
    /// on.
    pub fn developer_root_add(&mut self, key: &str) {
        let Some(on) = rootdebug::state() else { return };
        if !taunus_core::DEBUG_BUILD || !rootdebug::key_ok(key) || on.keys.iter().any(|k| k == key)
        {
            return;
        }
        let mut keys = on.keys.clone();
        keys.push(key.to_string());
        Self::authd(format!("rootdebug on - {}", keys.join(" ")), |_, r| {
            eprintln!("taunus-shell: rooted debugging computers: {r:?}")
        });
    }

    /// Shell start. Debug builds: rooted debugging that was on before the restart waits for Keep
    /// (release builds forget it with the restart).
    pub fn developer_root_boot(&mut self) {
        Self::authd("rootdebug status".into(), |sh, r| {
            if r.as_deref() != Ok("pending") {
                return;
            }
            if Settings::load().developer() {
                sh.ask(overlays::Ask::RootBoot);
            } else {
                Self::root_off();
            }
        });
    }

    pub fn tdt_auth_request(&mut self, key: &str, peer: &str) {
        let ok = key.len() == 64
            && key.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase());
        let peer: String =
            peer.chars().filter(|c| c.is_alphanumeric() || ".:-_".contains(*c)).take(40).collect();
        let peer = if peer.is_empty() { "unknown".to_string() } else { peer };
        if !ok || !Settings::load().developer() || self.lock.locked {
            // never pair a computer past the lock
            if ok {
                crate::report::check("tdt answer", tdt::answer(key, "deny"));
            }
            return;
        }
        self.ask(overlays::Ask::TdtAuth { key: key.into(), peer });
    }
}
