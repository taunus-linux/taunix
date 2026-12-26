//! End to end: the nested compositor + the real engine (GTK4 + WebKitGTK), no host window.
//! Needs WebKitGTK 6 installed, so it is ignored by default: `cargo test -p taunus-browser --
//! --ignored`.
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use taunus_browser::compositor::{self, Cmd, Out, Phase};

const PAGE: &str =
    "<html><body style='margin:0' onwheel='document.title=String(\"w\")+event.deltaY'>\
<input id=f style='display:block;width:100%;height:80px;font-size:30px' \
oninput='document.title=this.value'>\
<div style='height:2000px;background:rgb(255,0,0)'></div>\
<div style='height:2000px;background:rgb(0,0,255)'></div>\
</body></html>";

enum Got {
    Frame(Vec<u8>, u32),
    Editing(bool),
    Engine(serde_json::Value),
}

fn px(f: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = ((y * w + x) * 4) as usize;
    [f[i], f[i + 1], f[i + 2]]
}

struct Rig {
    rx: mpsc::Receiver<Got>,
    cmd: smithay::reexports::calloop::channel::Sender<Cmd>,
    frame: Option<(Vec<u8>, u32)>,
}

impl Rig {
    /// Waits until `f` is true for what came in (frames are acked like a host would).
    fn until(
        &mut self,
        what: &str,
        secs: u64,
        mut f: impl FnMut(&Got, &Option<(Vec<u8>, u32)>) -> bool,
    ) {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            let Ok(g) = self.rx.recv_timeout(Duration::from_millis(100)) else { continue };
            if let Got::Frame(b, w) = &g {
                self.frame = Some((b.clone(), *w));
                let _ = self.cmd.send(Cmd::Shown);
            }
            if f(&g, &self.frame) {
                return;
            }
        }
        panic!("timed out waiting for {what}");
    }
}

#[test]
#[ignore]
fn page_renders_takes_touch_and_text() {
    let (tx, rx) = mpsc::channel();
    let t2 = tx.clone();
    let (socket, cmd) = compositor::spawn((600, 800), move |o| {
        let _ = match o {
            Out::Frame(b) => t2.send(Got::Frame(b.as_bytes().to_vec(), b.width())),
            Out::Editing(e) => t2.send(Got::Editing(e)),
        };
    })
    .unwrap();
    let url = format!("data:text/html,{}", PAGE.replace('#', "%23"));
    let mut child = Command::new(env!("CARGO_BIN_EXE_taunus-webview"))
        .arg(&url)
        .env("WAYLAND_DISPLAY", &socket)
        .env("GDK_BACKEND", "wayland")
        .env_remove("DISPLAY")
        .env("GSK_RENDERER", "cairo")
        .env("GDK_DISABLE", "gl,vulkan,dmabuf,offload")
        .env("GTK_A11Y", "none")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str(&l) {
                let _ = tx.send(Got::Engine(v));
            }
        }
    });
    let mut r = Rig { rx, cmd: cmd.clone(), frame: None };

    // the page is drawn: red below the text field
    r.until("the page", 30, |_, f| {
        f.as_ref().is_some_and(|(b, w)| px(b, *w, 300, 400) == [255, 0, 0])
    });

    // the wheel scrolls: the field goes off the top
    for _ in 0..5 {
        cmd.send(Cmd::Scroll(300.0, 400.0, 0.0, -100.0)).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    r.until("wheel event", 10, |g, _| {
        matches!(g, Got::Engine(v) if v["title"].as_str().is_some_and(|t| t.starts_with('w')))
    });
    r.until("wheel scrolling", 10, |_, f| {
        f.as_ref().is_some_and(|(b, w)| px(b, *w, 300, 40) == [255, 0, 0])
    });
    // and back up
    for _ in 0..10 {
        cmd.send(Cmd::Scroll(300.0, 400.0, 0.0, 100.0)).unwrap();
        std::thread::sleep(Duration::from_millis(30));
    }
    r.until("wheel scrolling back", 10, |_, f| {
        f.as_ref().is_some_and(|(b, w)| px(b, *w, 300, 40) != [255, 0, 0])
    });

    // let the smooth scroll come to rest (no new frame for a while): a tap on a moving page only
    // stops it
    let end = Instant::now() + Duration::from_secs(5);
    while Instant::now() < end {
        std::thread::sleep(Duration::from_millis(300));
        let mut moved = false;
        while let Ok(g) = r.rx.try_recv() {
            if let Got::Frame(b, w) = g {
                r.frame = Some((b, w));
                let _ = r.cmd.send(Cmd::Shown);
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }

    // tap the text field: the page asks for text
    cmd.send(Cmd::Touch(Phase::Down, 300.0, 40.0)).unwrap();
    cmd.send(Cmd::Touch(Phase::Up, 300.0, 40.0)).unwrap();
    r.until("editing", 10, |g, _| matches!(g, Got::Editing(true)));

    // text goes in (oninput puts it into the title)
    cmd.send(Cmd::Text("héllo".into())).unwrap();
    r.until("the title", 10, |g, _| matches!(g, Got::Engine(v) if v["title"] == "héllo"));
    // keys: backspace
    cmd.send(Cmd::Key(14, true)).unwrap();
    cmd.send(Cmd::Key(14, false)).unwrap();
    r.until("backspace", 10, |g, _| matches!(g, Got::Engine(v) if v["title"] == "héll"));

    // a finger drag scrolls (2000 px of red, then blue)
    let steps = 30;
    cmd.send(Cmd::Touch(Phase::Down, 300.0, 700.0)).unwrap();
    for i in 1..=steps {
        cmd.send(Cmd::Touch(Phase::Move, 300.0, 700.0 - 600.0 * i as f64 / steps as f64)).unwrap();
        std::thread::sleep(Duration::from_millis(16));
    }
    cmd.send(Cmd::Touch(Phase::Up, 300.0, 100.0)).unwrap();
    // the field went off the top: red where it was
    r.until("touch scrolling", 10, |_, f| {
        f.as_ref().is_some_and(|(b, w)| px(b, *w, 300, 40) == [255, 0, 0])
    });
    // a long drag reaches the blue part
    for _ in 0..6 {
        cmd.send(Cmd::Touch(Phase::Down, 300.0, 750.0)).unwrap();
        for i in 1..=steps {
            cmd.send(Cmd::Touch(Phase::Move, 300.0, 750.0 - 700.0 * i as f64 / steps as f64))
                .unwrap();
            std::thread::sleep(Duration::from_millis(8));
        }
        cmd.send(Cmd::Touch(Phase::Up, 300.0, 50.0)).unwrap();
    }
    r.until("blue", 15, |_, f| f.as_ref().is_some_and(|(b, w)| px(b, *w, 300, 400) == [0, 0, 255]));

    // resize: the engine follows
    cmd.send(Cmd::Resize(400, 300)).unwrap();
    r.until(
        "resize",
        10,
        |g, _| matches!(g, Got::Frame(b, w) if *w == 400 && b.len() == 400 * 300 * 4),
    );

    writeln!(stdin, "{}", serde_json::json!({"load": "about:blank"})).unwrap();
    r.until("navigation", 10, |g, _| matches!(g, Got::Engine(v) if v["url"] == "about:blank"));
    drop(stdin);
    let _ = child.wait();
}

/// Starts the engine on `url` with its own data dir and `key` (handed in on a pipe, as keyd is not
/// there in tests) and returns the first non-empty title.
fn title_of(url: &str, data: &std::path::Path, key: u8) -> String {
    let mut fds = [0i32; 2];
    assert_eq!(unsafe { libc::pipe(fds.as_mut_ptr()) }, 0);
    assert_eq!(unsafe { libc::write(fds[1], [key; 32].as_ptr().cast(), 32) }, 32);
    unsafe { libc::close(fds[1]) };
    let (tx, rx) = mpsc::channel();
    let t2 = tx.clone();
    let (socket, cmd) = compositor::spawn((400, 300), move |o| {
        if let Out::Frame(_) = o {
            let _ = t2.send(None);
        }
    })
    .unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_taunus-webview"))
        .arg(url)
        .env("WAYLAND_DISPLAY", &socket)
        .env("GDK_BACKEND", "wayland")
        .env_remove("DISPLAY")
        .env("GSK_RENDERER", "cairo")
        .env("GDK_DISABLE", "gl,vulkan,dmabuf,offload")
        .env("XDG_DATA_HOME", data.join("data"))
        .env("XDG_CACHE_HOME", data.join("cache"))
        .env("TAUNUS_WEBVIEW_KEY_FD", fds[0].to_string())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    unsafe { libc::close(fds[0]) };
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&l) {
                if let Some(t) = v["title"].as_str().filter(|t| !t.is_empty()) {
                    let _ = tx.send(Some(t.to_string()));
                }
            }
        }
    });
    let end = Instant::now() + Duration::from_secs(20);
    let mut title = String::new();
    while Instant::now() < end && title.is_empty() {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Some(t)) => title = t,
            Ok(None) => {
                let _ = cmd.send(Cmd::Shown);
            }
            Err(_) => {}
        }
    }
    // a normal end: stdin closes (cookies get written then, too)
    drop(child.stdin.take());
    let _ = child.wait();
    title
}

#[test]
#[ignore]
fn cookies_survive_a_restart_encrypted() {
    // a tiny web server: one page that remembers a visitor in a cookie
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for s in l.incoming().map_while(Result::ok) {
            let mut s = s;
            let mut buf = [0u8; 4096];
            let _ = std::io::Read::read(&mut s, &mut buf);
            let body =
                "<script>document.title = document.cookie.includes('seen=1') ? 'again' : 'first';\
                        document.cookie = 'seen=1; max-age=86400; path=/';</script>";
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let dir = std::env::temp_dir().join(format!("taunus-cookies-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let url = format!("http://127.0.0.1:{port}/");
    assert_eq!(title_of(&url, &dir, 7), "first");
    assert_eq!(
        title_of(&url, &dir, 7),
        "again",
        "the cookie did not survive a restart of the engine"
    );
    // on disk: only the encrypted jar, the cookie is not readable in it
    let jar = std::fs::read(dir.join("data/taunus-browser/cookies.enc")).unwrap();
    assert!(
        !jar.windows(6).any(|w| w == b"seen=1" || w == b"seen\"\"")
            && !jar.windows(4).any(|w| w == b"seen")
    );
    let mut files = Vec::new();
    fn walk(p: &std::path::Path, out: &mut Vec<String>) {
        for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                walk(&e.path(), out)
            } else {
                out.push(e.path().display().to_string())
            }
        }
    }
    walk(&dir, &mut files);
    // (font and shader caches are not website data)
    files.retain(|f| !f.contains("/cache/fontconfig/") && !f.contains("shader"));
    assert_eq!(
        files,
        vec![dir.join("data/taunus-browser/cookies.enc").display().to_string()],
        "website data on disk"
    );
    // another key opens nothing: the visitor is new
    assert_eq!(title_of(&url, &dir, 8), "first");
    let _ = std::fs::remove_dir_all(&dir);
}
