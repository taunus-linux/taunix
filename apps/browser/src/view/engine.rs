//! The engine process `taunus-webview`: started, fed JSON lines, restarted.
use super::{post, post_from_thread, upload, Event, WebView};
use crate::engine_env;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

/// `taunus-webview` next to our own program (cargo builds, /usr/local/bin), else from PATH.
fn engine_path() -> std::path::PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("taunus-webview")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| "taunus-webview".into())
}

impl WebView {
    pub(super) fn start_engine(&self) -> Result<(), String> {
        let id = self.0.id;
        let mut c = Command::new(engine_path());
        let url = self.0.url.borrow().clone();
        if !url.is_empty() {
            c.arg(&url);
        }
        // only what the engine accepts (it would start itself over without the rest)
        c.env_clear().envs(std::env::vars_os().filter(|(k, _)| engine_env::keep(k)));
        c.env("WAYLAND_DISPLAY", &self.0.socket)
            .env("GDK_BACKEND", "wayland")
            // software drawing into shared memory: our compositor takes wl_shm buffers only
            .env("GSK_RENDERER", "cairo")
            .env("GDK_DISABLE", "gl,vulkan,dmabuf,offload")
            .env("GTK_A11Y", "none")
            .env("NO_AT_BRIDGE", "1")
            .envs(self.0.private.then_some(("TAUNUS_WEBVIEW_PRIVATE", "1")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        // the engine goes with us, also when we crash or get killed
        unsafe {
            use std::os::unix::process::CommandExt;
            c.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = c.spawn().map_err(|e| format!("taunus-webview: {e}"))?;
        let stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
                if v["choose"].is_object() {
                    upload::ask(id, v["choose"]["multiple"] == true);
                    continue;
                }
                post_from_thread(id, move || event(&v));
            }
        });
        *self.0.engine.borrow_mut() = Some((child, stdin));
        if self.0.zoom.get() != 1.0 {
            self.send(serde_json::json!({ "zoom": self.0.zoom.get() }));
        }
        Ok(())
    }

    pub(super) fn send(&self, v: serde_json::Value) {
        let mut e = self.0.engine.borrow_mut();
        let dead = match e.as_mut() {
            Some((c, stdin)) => {
                c.try_wait().ok().flatten().is_some() || writeln!(stdin, "{v}").is_err()
            }
            None => true,
        };
        if dead {
            *e = None;
        }
    }

    pub(super) fn alive(&self) -> bool {
        self.0
            .engine
            .borrow_mut()
            .as_mut()
            .is_some_and(|(c, _)| c.try_wait().ok().flatten().is_none())
    }

    pub(super) fn restart(&self) {
        if let Some((mut c, _)) = self.0.engine.borrow_mut().take() {
            let _ = c.kill();
            std::thread::spawn(move || c.wait());
        }
        if let Err(e) = self.start_engine() {
            post(self.0.id, Event::Fatal(e));
        }
    }
}

/// One line of the engine's output.
fn event(v: &serde_json::Value) -> Event {
    if let Some(u) = v["url"].as_str() {
        Event::Url(u.into())
    } else if let Some(t) = v["title"].as_str() {
        Event::Title(t.into())
    } else if let Some(p) = v["progress"].as_f64() {
        Event::Progress(p as f32)
    } else if let Some(l) = v["loading"].as_bool() {
        Event::Loading(l)
    } else if let Some(h) = v["history"].as_array() {
        Event::History { back: h[0] == true, forward: h[1] == true }
    } else if let Some(e) = v["error"].as_str() {
        Event::Error(e.into())
    } else if let Some(e) = v["fatal"].as_str() {
        Event::Fatal(e.into())
    } else {
        Event::Error(String::new())
    }
}
