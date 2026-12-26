//! A second Wayland connection on its own thread for what the shell does *to* the session (the
//! Slint windows use taunus-wl's connection):
//!   - open app windows (wlr-foreign-toplevel-management: list, activate, minimize, close) and their
//!     ext-foreign-toplevel-list identifiers (what `grim -T` takes for thumbnails)
//!   - the apps' sandbox socket (wp_security_context_v1): apps connecting through it get no layer
//!     shell, screen capture, virtual input or window management, so none can draw over the shell
//!   - typing for the on-screen keyboard (zwp_virtual_keyboard_v1)
//!   - text-field focus from apps (zwp_input_method_v2): shows/hides the keyboard
//!   - a companion phone's input (proto_input.rs)
//! Events go to the UI thread through `sink`; requests are sent from the UI thread on the proxies
//! (thread safe) followed by `flush()`.
use std::collections::HashMap;
use std::os::fd::{AsFd, AsRawFd, FromRawFd, OwnedFd};
use std::sync::{Arc, Mutex};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{registry_queue_init, GlobalListContents};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::ext::foreign_toplevel_list::v1::client::{
    ext_foreign_toplevel_handle_v1::{self as exth, ExtForeignToplevelHandleV1},
    ext_foreign_toplevel_list_v1::{self as extl, ExtForeignToplevelListV1},
};
use wayland_protocols::wp::security_context::v1::client::{
    wp_security_context_manager_v1::WpSecurityContextManagerV1,
    wp_security_context_v1::WpSecurityContextV1,
};
use wayland_protocols_misc::zwp_input_method_v2::client::{
    zwp_input_method_manager_v2::ZwpInputMethodManagerV2,
    zwp_input_method_v2::{self as im, ZwpInputMethodV2},
};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::{
    zwlr_foreign_toplevel_handle_v1::{self as wlrh, ZwlrForeignToplevelHandleV1},
    zwlr_foreign_toplevel_manager_v1::{self as wlrm, ZwlrForeignToplevelManagerV1},
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

#[path = "proto_input.rs"]
mod input;
pub use input::Field;

pub const MINIMIZED: u32 = 1;
pub const ACTIVATED: u32 = 2;

pub type Handle = ZwlrForeignToplevelHandleV1;

#[derive(Debug)]
pub enum Event {
    /// a window appeared or changed (sent on the protocol's `done`)
    Window {
        handle: Handle,
        title: String,
        app_id: String,
        states: Vec<u32>,
    },
    Closed(Handle),
    /// an app's text field got (true) or lost (false) focus
    TextInput(bool),
    /// the focused field, when it appears or changes
    Field(Field),
    /// a hardware key while the keyboard grab is held (evdev code)
    GrabKey {
        code: u32,
        pressed: bool,
    },
}

#[derive(Default, Clone)]
struct Ext {
    title: String,
    app_id: String,
    identifier: String,
}

pub struct Proto {
    conn: Connection,
    seat: Option<WlSeat>,
    vk: Option<ZwpVirtualKeyboardV1>,
    ext: Arc<Mutex<HashMap<ObjectId, Ext>>>,
    /// WAYLAND_DISPLAY for apps (the sandbox socket), if the compositor supports it
    pub sandbox: Option<String>,
    grab: grab::Grab,
    input: input::Input,
    _keep: Vec<Box<dyn std::any::Any + Send + Sync>>,
}

impl Proto {
    pub fn flush(&self) {
        let _ = self.conn.flush();
    }

    pub fn activate(&self, h: &Handle) {
        h.unset_minimized();
        if let Some(seat) = &self.seat {
            h.activate(seat);
        }
        self.flush();
    }
    pub fn minimize(&self, h: &Handle) {
        h.set_minimized();
    }
    pub fn close(&self, h: &Handle) {
        h.close();
        self.flush();
    }

    /// The ext-foreign-toplevel identifier of a window, matched by app id and title.
    pub fn ident_for(&self, app_id: &str, title: &str) -> Option<String> {
        let ext = self.ext.lock().unwrap();
        let same: Vec<&Ext> =
            ext.values().filter(|e| e.app_id == app_id && !e.identifier.is_empty()).collect();
        let exact: Vec<&&Ext> = same.iter().filter(|e| e.title == title).collect();
        if let Some(e) = exact.first() {
            return Some(e.identifier.clone());
        }
        (same.len() == 1).then(|| same[0].identifier.clone())
    }

    pub fn can_type(&self) -> bool {
        self.vk.is_some()
    }

    /// Press and release one key with the given modifiers (kbd::SHIFT, ALTGR ...).
    pub fn tap(&self, code: u32, mods: u32) {
        let Some(vk) = &self.vk else { return };
        let t = now_ms();
        vk.modifiers(mods, 0, 0, 0);
        vk.key(t, code, 1);
        vk.key(t, code, 0);
        if mods != 0 {
            vk.modifiers(0, 0, 0, 0);
        }
        self.flush();
    }
}

fn now_ms() -> u32 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    (ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000) as u32
}

type Sink = Box<dyn Fn(Event) + Send>;

#[derive(Default)]
struct Pending {
    title: String,
    app_id: String,
    states: Vec<u32>,
}

struct St {
    sink: Sink,
    pending: HashMap<ObjectId, Pending>,
    ext: Arc<Mutex<HashMap<ObjectId, Ext>>>,
    ext_pending: HashMap<ObjectId, Ext>,
    im_pending: bool,
    im_active: bool,
    /// as the input method describes it (until `done`), and as last told
    field: Field,
    field_told: Option<Field>,
    im_serial: Arc<std::sync::atomic::AtomicU32>,
    grab: grab::GrabSt,
    pass: Arc<Mutex<Option<ZwpVirtualKeyboardV1>>>,
}

#[path = "proto_grab.rs"]
mod grab;

/// Connect, bind everything, start the dispatch thread. Blocks until the globals are known.
pub fn start(sink: impl Fn(Event) + Send + 'static) -> Result<Arc<Proto>, String> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("taunus-proto".into())
        .spawn(move || {
            let ext = Arc::new(Mutex::new(HashMap::new()));
            let mut st = St {
                sink: Box::new(sink),
                pending: HashMap::new(),
                ext: ext.clone(),
                ext_pending: HashMap::new(),
                im_pending: false,
                im_active: false,
                field: Default::default(),
                field_told: None,
                im_serial: Default::default(),
                grab: Default::default(),
                pass: Default::default(),
            };
            let (proto, mut queue) = match init(&mut st) {
                Ok(v) => v,
                Err(e) => {
                    let _ = tx.send(Err(e));
                    return;
                }
            };
            let _ = tx.send(Ok(proto));
            loop {
                if let Err(e) = queue.blocking_dispatch(&mut st) {
                    eprintln!("taunus-shell: protocol connection: {e}");
                    return;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    rx.recv().map_err(|e| e.to_string())?
}

fn init(st: &mut St) -> Result<(Arc<Proto>, wayland_client::EventQueue<St>), String> {
    let ext = st.ext.clone();
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let (globals, mut queue) = registry_queue_init::<St>(&conn).map_err(|e| e.to_string())?;
    let qh = queue.handle();
    let seat: Option<WlSeat> = globals.bind(&qh, 1..=1, ()).ok();
    let mut keep: Vec<Box<dyn std::any::Any + Send + Sync>> = Vec::new();

    match globals.bind::<ZwlrForeignToplevelManagerV1, _, _>(&qh, 1..=3, ()) {
        Ok(m) => keep.push(Box::new(m)),
        Err(_) => eprintln!("taunus-shell: no foreign-toplevel support"),
    }
    if let Ok(l) = globals.bind::<ExtForeignToplevelListV1, _, _>(&qh, 1..=1, ()) {
        keep.push(Box::new(l));
    }

    let vk = match (&seat, globals.bind::<ZwpVirtualKeyboardManagerV1, _, _>(&qh, 1..=1, ())) {
        (Some(seat), Ok(mgr)) => {
            let vk = mgr.create_virtual_keyboard(seat, &qh, ());
            match keymap_fd() {
                Ok((fd, len)) => vk.keymap(1, fd.as_fd(), len),
                Err(e) => eprintln!("taunus-shell: keymap: {e}"),
            }
            st.grab.vkm = Some(mgr.clone());
            st.grab.seat = Some(seat.clone());
            keep.push(Box::new(mgr));
            Some(vk)
        }
        _ => {
            eprintln!("taunus-shell: no virtual-keyboard support, the keyboard cannot type");
            None
        }
    };

    let mut grab = grab::Grab { qh: Some(qh.clone()), pass: st.pass.clone(), ..Default::default() };
    if let (Some(seat), Ok(mgr)) =
        (&seat, globals.bind::<ZwpInputMethodManagerV2, _, _>(&qh, 1..=1, ()))
    {
        let im = mgr.get_input_method(seat, &qh, ());
        grab.im = Some(im.clone());
        keep.push(Box::new(im));
        keep.push(Box::new(mgr));
    } else {
        eprintln!(
            "taunus-shell: no input-method support, the keyboard does not follow text fields"
        );
    }

    let sandbox = match globals.bind::<WpSecurityContextManagerV1, _, _>(&qh, 1..=1, ()) {
        Ok(mgr) => match sandbox_socket(&mgr, &qh) {
            Ok((path, k)) => {
                keep.extend(k);
                keep.push(Box::new(mgr));
                Some(path)
            }
            Err(e) => {
                eprintln!("taunus-shell: sandbox socket: {e}");
                None
            }
        },
        Err(_) => {
            eprintln!(
                "taunus-shell: compositor has no security-context support, apps are not sandboxed"
            );
            None
        }
    };

    let mut input = input::Input { serial: st.im_serial.clone(), ..Default::default() };
    if let (Some(seat), Ok(mgr)) =
        (&seat, globals.bind::<ZwlrVirtualPointerManagerV1, _, _>(&qh, 1..=2, ()))
    {
        input.pointer = Some(mgr.create_virtual_pointer(Some(seat), &qh, ()));
        keep.push(Box::new(mgr));
    }

    // registers the sandbox listener and brings in the windows that are already open
    queue.roundtrip(st).map_err(|e| e.to_string())?;
    let proto = Arc::new(Proto { conn, seat, vk, ext, sandbox, grab, input, _keep: keep });
    Ok((proto, queue))
}

fn keymap_fd() -> std::io::Result<(OwnedFd, u32)> {
    let data = format!("{}\0", taunus_kbd::KEYMAP);
    let name = std::ffi::CString::new("taunus-keymap").unwrap();
    let raw = unsafe { libc::memfd_create(name.as_ptr(), libc::MFD_CLOEXEC) };
    if raw < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let fd = unsafe { OwnedFd::from_raw_fd(raw) };
    let mut f = std::fs::File::from(fd.try_clone()?);
    std::io::Write::write_all(&mut f, data.as_bytes())?;
    Ok((fd, data.len() as u32))
}

/// $XDG_RUNTIME_DIR/taunus-apps.sock, served by the compositor with a security context attached
/// until we close the write end of the pipe (kept for the life of the shell).
fn sandbox_socket(
    mgr: &WpSecurityContextManagerV1,
    qh: &QueueHandle<St>,
) -> std::io::Result<(String, Vec<Box<dyn std::any::Any + Send + Sync>>)> {
    let path = taunus_core::paths::runtime_dir().join("taunus-apps.sock");
    let _ = std::fs::remove_file(&path);
    let listener = std::os::unix::net::UnixListener::bind(&path)?;
    let mut fds = [0i32; 2];
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
    let ctx: WpSecurityContextV1 = mgr.create_listener(listener.as_fd(), r.as_fd(), qh, ());
    ctx.set_sandbox_engine("de.taunus.Shell".into());
    ctx.set_app_id("taunus-app".into());
    ctx.set_instance_id(std::process::id().to_string());
    ctx.commit();
    // the compositor got its own copies of both fds with the commit; r is dropped (closed) here
    let _ = r.as_raw_fd();
    Ok((path.to_string_lossy().into_owned(), vec![Box::new(listener), Box::new(w), Box::new(ctx)]))
}

// ------------------------------------------------------------------ dispatch

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for St {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

macro_rules! ignore {
    ($($t:ty),*) => {$(
        impl Dispatch<$t, ()> for St {
            fn event(_: &mut Self, _: &$t, _: <$t as Proxy>::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
        }
    )*};
}
ignore!(
    WlSeat,
    ZwpVirtualKeyboardManagerV1,
    ZwpVirtualKeyboardV1,
    ZwpInputMethodManagerV2,
    WpSecurityContextManagerV1,
    WpSecurityContextV1,
    ZwlrVirtualPointerManagerV1,
    ZwlrVirtualPointerV1
);

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        ev: wlrm::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wlrm::Event::Toplevel { toplevel } = ev {
            st.pending.insert(toplevel.id(), Pending::default());
        }
    }
    event_created_child!(St, ZwlrForeignToplevelManagerV1, [wlrm::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ())]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for St {
    fn event(
        st: &mut Self,
        h: &ZwlrForeignToplevelHandleV1,
        ev: wlrh::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let p = st.pending.entry(h.id()).or_default();
        match ev {
            wlrh::Event::Title { title } => p.title = title,
            wlrh::Event::AppId { app_id } => p.app_id = app_id,
            wlrh::Event::State { state } => {
                p.states = state
                    .chunks_exact(4)
                    .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
                    .collect();
            }
            wlrh::Event::Done => {
                let (title, app_id, states) = (p.title.clone(), p.app_id.clone(), p.states.clone());
                (st.sink)(Event::Window { handle: h.clone(), title, app_id, states });
            }
            wlrh::Event::Closed => {
                st.pending.remove(&h.id());
                (st.sink)(Event::Closed(h.clone()));
                h.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, ()> for St {
    fn event(
        st: &mut Self,
        _: &ExtForeignToplevelListV1,
        ev: extl::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let extl::Event::Toplevel { toplevel } = ev {
            st.ext_pending.insert(toplevel.id(), Ext::default());
        }
    }
    event_created_child!(St, ExtForeignToplevelListV1, [extl::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ())]);
}

impl Dispatch<ExtForeignToplevelHandleV1, ()> for St {
    fn event(
        st: &mut Self,
        h: &ExtForeignToplevelHandleV1,
        ev: exth::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let e = st.ext_pending.entry(h.id()).or_default();
        match ev {
            exth::Event::Title { title } => e.title = title,
            exth::Event::AppId { app_id } => e.app_id = app_id,
            exth::Event::Identifier { identifier } => e.identifier = identifier,
            exth::Event::Done => {
                let e = e.clone();
                st.ext.lock().unwrap().insert(h.id(), e);
            }
            exth::Event::Closed => {
                st.ext_pending.remove(&h.id());
                st.ext.lock().unwrap().remove(&h.id());
                h.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<ZwpInputMethodV2, ()> for St {
    fn event(
        st: &mut Self,
        _: &ZwpInputMethodV2,
        ev: im::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            im::Event::Activate => {
                st.im_pending = true;
                st.field = Field::default();
                st.field_told = None;
            }
            im::Event::Deactivate => st.im_pending = false,
            im::Event::SurroundingText { text, .. } => st.field.text = Some(text),
            im::Event::ContentType { hint, purpose } => st.field.content(hint, purpose),
            im::Event::Done => {
                st.im_serial.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if st.im_pending != st.im_active {
                    st.im_active = st.im_pending;
                    (st.sink)(Event::TextInput(st.im_active));
                }
                let told = st.field.told();
                if st.im_active && st.field_told.as_ref() != Some(&told) {
                    st.field_told = Some(told.clone());
                    (st.sink)(Event::Field(told));
                }
            }
            im::Event::Unavailable => {
                eprintln!("taunus-shell: another input method is running (taunus-osk?)")
            }
            _ => {}
        }
    }
}
