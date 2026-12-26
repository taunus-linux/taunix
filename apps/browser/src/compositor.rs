//! A one-window Wayland compositor that lives inside a Slint app.
//!
//! The web engine (taunus-webview: GTK4 + WebKitGTK) connects to it as a normal Wayland client. Its window is
//! "fullscreen" at the size of the Slint element; every commit is composed (toplevel, subsurfaces, popups such as
//! <select> lists) into one RGBA picture that goes to Slint. Touch, pointer and keys come back the other way, and
//! text-input-v3 tells when a text field on the page has focus (so the host can raise the on-screen keyboard).
//! Buffers are wl_shm only: the engine draws in software into shared memory (no GPU buffer sharing yet).
use slint::{Rgba8Pixel, SharedPixelBuffer};
use smithay::delegate_compositor;
use smithay::delegate_data_device;
use smithay::delegate_output;
use smithay::delegate_seat;
use smithay::delegate_shm;
use smithay::delegate_xdg_shell;
use smithay::input::keyboard::{FilterResult, KeyboardHandle};
use smithay::input::pointer::{AxisFrame, ButtonEvent, MotionEvent, PointerHandle};
use smithay::input::touch::{DownEvent, MotionEvent as TouchMotion, TouchHandle, UpEvent};
use smithay::input::{Seat, SeatHandler, SeatState};
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::channel::{channel, Channel, Event as ChEvent, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode as CMode, PostAction};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use smithay::reexports::wayland_protocols::xdg::shell::server::xdg_toplevel;
use smithay::reexports::wayland_server::backend::{
    ClientData, ClientId, DisconnectReason, ObjectId,
};
use smithay::reexports::wayland_server::protocol::{
    wl_buffer, wl_callback, wl_seat, wl_surface::WlSurface,
};
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, Display, DisplayHandle, GlobalDispatch, New, Resource,
};
use smithay::utils::{Logical, Point, Rectangle, Transform, SERIAL_COUNTER};
use smithay::wayland::buffer::BufferHandler;
use smithay::wayland::compositor::{
    get_parent, with_states, with_surface_tree_downward, BufferAssignment, CompositorClientState,
    CompositorHandler, CompositorState, SubsurfaceCachedState, SurfaceAttributes, TraversalAction,
};
use smithay::wayland::output::{OutputHandler, OutputManagerState};
use smithay::wayland::selection::data_device::{
    ClientDndGrabHandler, DataDeviceHandler, DataDeviceState, ServerDndGrabHandler,
};
use smithay::wayland::selection::SelectionHandler;
use smithay::wayland::shell::xdg::{
    PopupSurface, PositionerState, SurfaceCachedState, ToplevelSurface, XdgPopupSurfaceData,
    XdgShellHandler, XdgShellState, XdgToplevelSurfaceData,
};
use smithay::wayland::shm::{with_buffer_contents, ShmHandler, ShmState};
use smithay::wayland::socket::ListeningSocketSource;
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// From the host (Slint side) to the compositor thread.
pub enum Cmd {
    Resize(i32, i32),
    /// touch-style press/move/release (scrolls and taps like a finger)
    Touch(Phase, f64, f64),
    /// pointer move without a press (hover)
    Hover(f64, f64),
    /// a mouse button other than the left one (code: BTN_RIGHT 0x111, BTN_MIDDLE 0x112)
    Button(u32, bool, f64, f64),
    Scroll(f64, f64, f64, f64),
    /// evdev key code, pressed
    Key(u32, bool),
    /// text for the field that has focus (commit_string), or typed key by key if no field asked for text
    Text(String),
    /// the last picture is on screen: the client may draw the next one
    Shown,
    /// the page is gone (the channel stays open: the frame callback holds a sender for `Shown`)
    Quit,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

/// From the compositor thread to the host.
pub enum Out {
    Frame(SharedPixelBuffer<Rgba8Pixel>),
    /// a text field has focus (true) or lost it
    Editing(bool),
}

/// Pixels of one surface (RGBA, premultiplied), copied from its last buffer.
#[derive(Default)]
struct Pixels {
    w: i32,
    h: i32,
    px: Vec<u8>,
}

#[derive(Default)]
struct ClientState {
    compositor: CompositorClientState,
}
impl ClientData for ClientState {
    fn initialized(&self, _: ClientId) {}
    fn disconnected(&self, _: ClientId, _: DisconnectReason) {}
}

#[derive(Default)]
struct TextInput {
    serial: u32,
    pending: Option<bool>,
    enabled: bool,
}

struct St {
    dh: DisplayHandle,
    compositor: CompositorState,
    xdg: XdgShellState,
    shm: ShmState,
    seat_state: SeatState<St>,
    _output_state: OutputManagerState,
    /// GTK needs a clipboard to start (copy/paste works inside the page)
    data_device: DataDeviceState,
    output: Output,
    seat: Seat<St>,
    keyboard: KeyboardHandle<St>,
    pointer: PointerHandle<St>,
    touch: TouchHandle<St>,
    size: (i32, i32),
    toplevel: Option<ToplevelSurface>,
    popups: Vec<PopupSurface>,
    /// where each popup surface was drawn last (for input)
    popup_at: Vec<(WlSurface, Point<i32, Logical>, (i32, i32))>,
    callbacks: Vec<wl_callback::WlCallback>,
    dirty: bool,
    /// a picture went to the host and is not on screen yet
    waiting: Option<Instant>,
    text_inputs: Vec<zwp_text_input_v3::ZwpTextInputV3>,
    ti: HashMap<ObjectId, TextInput>,
    editing: bool,
    touching: Option<(WlSurface, Point<f64, Logical>)>,
    start: Instant,
    out: Box<dyn FnMut(Out) + Send>,
    /// the host dropped its WebView
    quit: bool,
}

thread_local! {
    static PIXELS: RefCell<HashMap<ObjectId, Pixels>> = RefCell::new(HashMap::new());
}

impl St {
    fn time(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }

    fn configure_toplevel(&self) {
        let Some(t) = &self.toplevel else { return };
        let (w, h) = self.size;
        t.with_pending_state(|s| {
            s.size = Some((w, h).into());
            s.states.set(xdg_toplevel::State::Fullscreen);
            s.states.set(xdg_toplevel::State::Activated);
        });
        if initial_sent_toplevel(t.wl_surface()) {
            t.send_pending_configure();
        }
    }

    /// The topmost surface at `p`, with its origin.
    fn under(&self, p: Point<f64, Logical>) -> Option<(WlSurface, Point<f64, Logical>)> {
        for (s, at, (w, h)) in self.popup_at.iter().rev() {
            let r = Rectangle::new(*at, (*w, *h).into());
            if r.to_f64().contains(p) {
                return Some((s.clone(), at.to_f64()));
            }
        }
        let t = self.toplevel.as_ref()?;
        let g = geometry(t.wl_surface());
        Some((t.wl_surface().clone(), neg(g.loc).to_f64()))
    }

    /// A tap outside open popups closes them (like a click outside a menu).
    fn dismiss_popups(&mut self, p: Point<f64, Logical>) {
        let inside = self
            .popup_at
            .iter()
            .any(|(_, at, (w, h))| Rectangle::new(*at, (*w, *h).into()).to_f64().contains(p));
        if !inside {
            for pp in self.popups.drain(..) {
                pp.send_popup_done();
            }
        }
    }

    fn set_editing(&mut self) {
        let e = self.ti.values().any(|t| t.enabled);
        if e != self.editing {
            self.editing = e;
            (self.out)(Out::Editing(e));
        }
    }

    fn cmd(&mut self, c: Cmd) {
        let time = self.time();
        match c {
            Cmd::Resize(w, h) => {
                let (w, h) = (w.max(1), h.max(1));
                if (w, h) != self.size {
                    self.size = (w, h);
                    let mode = Mode { size: (w, h).into(), refresh: 60_000 };
                    self.output.change_current_state(Some(mode), None, None, None);
                    self.output.set_preferred(mode);
                    self.configure_toplevel();
                }
            }
            Cmd::Touch(phase, x, y) => {
                let p: Point<f64, Logical> = (x, y).into();
                let serial = SERIAL_COUNTER.next_serial();
                let slot = Some(0).into();
                let touch = self.touch.clone();
                match phase {
                    Phase::Down => {
                        self.dismiss_popups(p);
                        let focus = self.under(p);
                        self.touching = focus.clone();
                        // keyboard follows the finger (text fields, the page)
                        if let Some((s, _)) = &focus {
                            let top = root(s);
                            if self.keyboard.current_focus().as_ref() != Some(&top) {
                                self.focus_keyboard(top);
                            }
                        }
                        touch.down(self, focus, &DownEvent { slot, location: p, serial, time });
                    }
                    Phase::Move => {
                        let focus = self.touching.clone();
                        touch.motion(self, focus, &TouchMotion { slot, location: p, time });
                    }
                    Phase::Up => {
                        touch.up(self, &UpEvent { slot, serial, time });
                        self.touching = None;
                    }
                    Phase::Cancel => {
                        touch.cancel(self);
                        self.touching = None;
                    }
                }
                touch.frame(self);
            }
            Cmd::Hover(x, y) => {
                let p: Point<f64, Logical> = (x, y).into();
                let focus = self.under(p);
                let pointer = self.pointer.clone();
                pointer.motion(
                    self,
                    focus,
                    &MotionEvent { location: p, serial: SERIAL_COUNTER.next_serial(), time },
                );
                pointer.frame(self);
            }
            Cmd::Button(button, pressed, x, y) => {
                let p: Point<f64, Logical> = (x, y).into();
                if pressed {
                    self.dismiss_popups(p);
                }
                let focus = self.under(p);
                let pointer = self.pointer.clone();
                pointer.motion(
                    self,
                    focus,
                    &MotionEvent { location: p, serial: SERIAL_COUNTER.next_serial(), time },
                );
                let state = if pressed {
                    smithay::backend::input::ButtonState::Pressed
                } else {
                    smithay::backend::input::ButtonState::Released
                };
                pointer.button(
                    self,
                    &ButtonEvent { serial: SERIAL_COUNTER.next_serial(), time, button, state },
                );
                pointer.frame(self);
            }
            Cmd::Scroll(x, y, dx, dy) => {
                let p: Point<f64, Logical> = (x, y).into();
                let focus = self.under(p);
                let pointer = self.pointer.clone();
                pointer.motion(
                    self,
                    focus,
                    &MotionEvent { location: p, serial: SERIAL_COUNTER.next_serial(), time },
                );
                // its own frame: GTK delivers only the motion of a frame that has both, and drops the scroll
                pointer.frame(self);
                use smithay::backend::input::{Axis, AxisSource};
                // Slint: positive delta = content moves down (wheel up); Wayland: positive = scroll down
                // as a mouse wheel: 15 px per notch (120 = one notch)
                let mut f = AxisFrame::new(time).source(AxisSource::Wheel);
                if dx != 0.0 {
                    f = f
                        .value(Axis::Horizontal, -dx)
                        .v120(Axis::Horizontal, (-dx * 8.0).round() as i32);
                }
                if dy != 0.0 {
                    f = f
                        .value(Axis::Vertical, -dy)
                        .v120(Axis::Vertical, (-dy * 8.0).round() as i32);
                }
                pointer.axis(self, f);
                pointer.frame(self);
            }
            Cmd::Key(code, pressed) => {
                let kb = self.keyboard.clone();
                let state = if pressed {
                    smithay::backend::input::KeyState::Pressed
                } else {
                    smithay::backend::input::KeyState::Released
                };
                kb.input::<(), _>(
                    self,
                    (code + 8).into(),
                    state,
                    SERIAL_COUNTER.next_serial(),
                    time,
                    |_, _, _| FilterResult::Forward,
                );
            }
            Cmd::Text(text) => {
                let focused = self.keyboard.current_focus();
                let ti = focused.as_ref().and_then(|s| {
                    self.text_inputs.iter().find(|t| {
                        t.id().same_client_as(&s.id())
                            && self.ti.get(&t.id()).is_some_and(|x| x.enabled)
                    })
                });
                if let Some(t) = ti {
                    t.commit_string(Some(text));
                    t.done(self.ti[&t.id()].serial);
                } else {
                    for c in text.chars() {
                        self.type_char(c);
                    }
                }
            }
            Cmd::Quit => self.quit = true,
            Cmd::Shown => {
                self.waiting = None;
                let t = self.time();
                for cb in self.callbacks.drain(..) {
                    cb.done(t);
                }
            }
        }
    }

    fn type_char(&mut self, c: char) {
        let Some((code, mods)) = taunus_kbd::keys_for(c) else { return };
        let mut held = vec![];
        if mods & taunus_kbd::SHIFT != 0 {
            held.push(42); // KEY_LEFTSHIFT
        }
        if mods & taunus_kbd::ALTGR != 0 {
            held.push(100); // KEY_RIGHTALT
        }
        for k in &held {
            self.cmd(Cmd::Key(*k, true));
        }
        self.cmd(Cmd::Key(code, true));
        self.cmd(Cmd::Key(code, false));
        for k in held.iter().rev() {
            self.cmd(Cmd::Key(*k, false));
        }
    }

    fn focus_keyboard(&mut self, s: WlSurface) {
        let kb = self.keyboard.clone();
        kb.set_focus(self, Some(s.clone()), SERIAL_COUNTER.next_serial());
        for t in &self.text_inputs {
            if t.id().same_client_as(&s.id()) {
                t.enter(&s);
            }
        }
    }

    /// Takes the new buffers of every surface of the tree below `top`.
    fn take_buffers(&mut self, top: &WlSurface) {
        let mut cbs = vec![];
        with_surface_tree_downward(
            top,
            (),
            |_, _, _| TraversalAction::DoChildren(()),
            |s, states, _| {
                let mut g = states.cached_state.get::<SurfaceAttributes>();
                let attrs = g.current();
                cbs.extend(attrs.frame_callbacks.drain(..));
                match attrs.buffer.take() {
                    Some(BufferAssignment::NewBuffer(b)) => {
                        copy_buffer(s, &b);
                        b.release();
                    }
                    Some(BufferAssignment::Removed) => {
                        PIXELS.with(|p| p.borrow_mut().remove(&s.id()));
                    }
                    None => {}
                }
            },
            |_, _, _| true,
        );
        self.callbacks.extend(cbs);
    }

    /// Composes toplevel + popups into one picture and hands it to the host.
    fn compose(&mut self) {
        let Some(t) = self.toplevel.clone() else { return };
        let (w, h) = self.size;
        let mut out = SharedPixelBuffer::<Rgba8Pixel>::new(w as u32, h as u32);
        {
            let dst = out.make_mut_bytes();
            // white below the page while it has no picture yet
            dst.fill(255);
            let g = geometry(t.wl_surface());
            draw_tree(dst, w, h, t.wl_surface(), neg(g.loc), true);
            self.popups.retain(|p| p.alive());
            self.popup_at.clear();
            for p in self.popups.clone() {
                let Some(at) = popup_origin(&p, &t) else { continue };
                draw_tree(dst, w, h, p.wl_surface(), at, false);
                let size = PIXELS
                    .with(|px| px.borrow().get(&p.wl_surface().id()).map(|x| (x.w, x.h)))
                    .unwrap_or((0, 0));
                self.popup_at.push((p.wl_surface().clone(), at, size));
            }
        }
        self.dirty = false;
        self.waiting = Some(Instant::now());
        dump(&out);
        (self.out)(Out::Frame(out));
    }
}

/// TAUNUS_WEB_DUMP=/path.png: the composed picture, at most once a second and always the newest one in the end
/// (debugging without a screen). Written on its own thread.
fn dump(buf: &SharedPixelBuffer<Rgba8Pixel>) {
    static TX: std::sync::OnceLock<Option<std::sync::mpsc::Sender<SharedPixelBuffer<Rgba8Pixel>>>> =
        std::sync::OnceLock::new();
    let tx = TX.get_or_init(|| {
        let path = std::env::var_os("TAUNUS_WEB_DUMP")?;
        let (tx, rx) = std::sync::mpsc::channel::<SharedPixelBuffer<Rgba8Pixel>>();
        std::thread::spawn(move || {
            while let Ok(mut buf) = rx.recv() {
                std::thread::sleep(Duration::from_secs(1));
                while let Ok(b) = rx.try_recv() {
                    buf = b;
                }
                let rgb: Vec<u8> =
                    buf.as_bytes().chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
                let img = taunus_wallpaper::Image {
                    w: buf.width() as usize,
                    h: buf.height() as usize,
                    rgb,
                };
                let _ = taunus_wallpaper::write_png(&img, std::path::Path::new(&path));
            }
        });
        Some(tx)
    });
    if let Some(tx) = tx {
        let _ = tx.send(buf.clone());
    }
}

fn neg(p: Point<i32, Logical>) -> Point<i32, Logical> {
    (-p.x, -p.y).into()
}

fn root(s: &WlSurface) -> WlSurface {
    let mut s = s.clone();
    while let Some(p) = get_parent(&s) {
        s = p;
    }
    s
}

fn geometry(s: &WlSurface) -> Rectangle<i32, Logical> {
    with_states(s, |st| st.cached_state.get::<SurfaceCachedState>().current().geometry)
        .unwrap_or_default()
}

fn initial_sent_toplevel(s: &WlSurface) -> bool {
    with_states(s, |st| {
        st.data_map
            .get::<XdgToplevelSurfaceData>()
            .map(|d| d.lock().unwrap().initial_configure_sent)
    })
    .unwrap_or(false)
}

fn initial_sent_popup(s: &WlSurface) -> bool {
    with_states(s, |st| {
        st.data_map.get::<XdgPopupSurfaceData>().map(|d| d.lock().unwrap().initial_configure_sent)
    })
    .unwrap_or(false)
}

/// Where a popup's surface origin is on our picture (popups of popups: their parent's place first).
fn popup_origin(p: &PopupSurface, top: &ToplevelSurface) -> Option<Point<i32, Logical>> {
    let parent = p.get_parent_surface()?;
    let parent_origin = if &parent == top.wl_surface() {
        neg(geometry(&parent).loc)
    } else {
        // a nested popup: find it among the known ones by walking the xdg parents
        let pp = with_states(&parent, |st| {
            st.data_map
                .get::<XdgPopupSurfaceData>()
                .map(|d| (d.lock().unwrap().parent.clone(), d.lock().unwrap().current.geometry))
        })?;
        let (grand, g) = pp;
        let grand = grand?;
        let grand_origin =
            if &grand == top.wl_surface() { neg(geometry(&grand).loc) } else { return None };
        grand_origin + geometry(&grand).loc + g.loc - geometry(&parent).loc
    };
    let g = p.with_pending_state(|s| s.geometry);
    Some(parent_origin + geometry(&parent).loc + g.loc - geometry(p.wl_surface()).loc)
}

fn draw_tree(
    dst: &mut [u8],
    w: i32,
    h: i32,
    top: &WlSurface,
    at: Point<i32, Logical>,
    opaque_first: bool,
) {
    let mut first = opaque_first;
    with_surface_tree_downward(
        top,
        at,
        |_, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
            }
            TraversalAction::DoChildren(loc)
        },
        |s, states, loc| {
            let mut loc = *loc;
            if states.role == Some("subsurface") {
                loc += states.cached_state.get::<SubsurfaceCachedState>().current().location;
            }
            PIXELS.with(|p| {
                if let Some(px) = p.borrow().get(&s.id()) {
                    blit(dst, w, h, px, loc.x, loc.y, first);
                }
            });
            first = false;
        },
        |_, _, _| true,
    );
}

/// Copies (or blends, premultiplied "over") `src` into `dst` at (x, y).
fn blit(dst: &mut [u8], w: i32, h: i32, src: &Pixels, x: i32, y: i32, copy: bool) {
    let x0 = x.max(0);
    let x1 = (x + src.w).min(w);
    if x1 <= x0 {
        return;
    }
    for sy in 0..src.h {
        let dy = y + sy;
        if dy < 0 || dy >= h {
            continue;
        }
        let s =
            &src.px[((sy * src.w + (x0 - x)) * 4) as usize..((sy * src.w + (x1 - x)) * 4) as usize];
        let d = &mut dst[((dy * w + x0) * 4) as usize..((dy * w + x1) * 4) as usize];
        if copy {
            d.copy_from_slice(s);
        } else {
            for (d, s) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
                let a = s[3] as u32;
                if a == 255 {
                    d.copy_from_slice(s);
                } else if a != 0 {
                    for i in 0..4 {
                        d[i] = (s[i] as u32 + d[i] as u32 * (255 - a) / 255) as u8;
                    }
                }
            }
        }
    }
}

/// wl_shm ARGB/XRGB8888 (bytes B,G,R,A) → RGBA premultiplied.
fn copy_buffer(s: &WlSurface, b: &wl_buffer::WlBuffer) {
    let r = with_buffer_contents(b, |ptr, len, d| {
        let (w, h, stride) = (d.width, d.height, d.stride);
        let opaque =
            d.format == smithay::reexports::wayland_server::protocol::wl_shm::Format::Xrgb8888;
        let src = unsafe {
            std::slice::from_raw_parts(ptr.add(d.offset as usize), len - d.offset as usize)
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            let row = &src[(y * stride) as usize..(y * stride + w * 4) as usize];
            let out = &mut px[(y * w * 4) as usize..((y + 1) * w * 4) as usize];
            for (o, i) in out.chunks_exact_mut(4).zip(row.chunks_exact(4)) {
                o[0] = i[2];
                o[1] = i[1];
                o[2] = i[0];
                o[3] = if opaque { 255 } else { i[3] };
            }
        }
        Pixels { w, h, px }
    });
    match r {
        Ok(px) => PIXELS.with(|p| {
            p.borrow_mut().insert(s.id(), px);
        }),
        Err(e) => eprintln!("taunus-browser: buffer: {e:?} (only wl_shm is supported)"),
    }
}

impl CompositorHandler for St {
    fn compositor_state(&mut self) -> &mut CompositorState {
        &mut self.compositor
    }
    fn client_compositor_state<'a>(&self, client: &'a Client) -> &'a CompositorClientState {
        &client.get_data::<ClientState>().unwrap().compositor
    }
    /// popups, tooltips, `<select>` lists: their pixels go with them
    fn destroyed(&mut self, surface: &WlSurface) {
        PIXELS.with(|p| p.borrow_mut().remove(&surface.id()));
        self.dirty = true;
    }
    fn commit(&mut self, surface: &WlSurface) {
        let top = root(surface);
        // first commit of a role: the initial configure
        if let Some(t) = self.toplevel.clone().filter(|t| t.wl_surface() == &top) {
            if !initial_sent_toplevel(&top) {
                self.configure_toplevel();
                t.send_configure();
                self.focus_keyboard(top.clone());
            }
        }
        if let Some(p) = self.popups.iter().find(|p| p.wl_surface() == &top) {
            if !initial_sent_popup(&top) {
                let _ = p.send_configure();
            }
        }
        self.take_buffers(&top);
        self.dirty = true;
    }
}

impl BufferHandler for St {
    fn buffer_destroyed(&mut self, _: &wl_buffer::WlBuffer) {}
}

impl ShmHandler for St {
    fn shm_state(&self) -> &ShmState {
        &self.shm
    }
}

impl XdgShellHandler for St {
    fn xdg_shell_state(&mut self) -> &mut XdgShellState {
        &mut self.xdg
    }
    fn new_toplevel(&mut self, surface: ToplevelSurface) {
        // one window: a newer one (GTK dialogs) replaces the picture only if the first is gone
        if self.toplevel.as_ref().is_none_or(|t| !t.alive()) {
            self.toplevel = Some(surface);
            self.configure_toplevel();
        }
    }
    fn new_popup(&mut self, surface: PopupSurface, positioner: PositionerState) {
        surface.with_pending_state(|s| s.geometry = self.constrain(&positioner));
        self.popups.push(surface);
    }
    fn grab(&mut self, _: PopupSurface, _: wl_seat::WlSeat, _: smithay::utils::Serial) {}
    fn reposition_request(
        &mut self,
        surface: PopupSurface,
        positioner: PositionerState,
        token: u32,
    ) {
        let g = self.constrain(&positioner);
        surface.with_pending_state(|s| {
            s.geometry = g;
            s.positioner = positioner;
        });
        surface.send_repositioned(token);
        let _ = surface.send_pending_configure();
    }
    fn toplevel_destroyed(&mut self, surface: ToplevelSurface) {
        if self.toplevel.as_ref() == Some(&surface) {
            self.toplevel = None;
        }
    }
}

impl St {
    /// Keeps a popup on our picture: flipped/slid back inside if it would stick out.
    fn constrain(&self, p: &PositionerState) -> Rectangle<i32, Logical> {
        let mut g = p.get_geometry();
        let (w, h) = self.size;
        let parent_at =
            self.toplevel.as_ref().map(|_| Point::<i32, Logical>::from((0, 0))).unwrap_or_default();
        let abs = parent_at + g.loc;
        if abs.y + g.size.h > h {
            // above the anchor instead (menus near the bottom)
            let above = p.anchor_rect.loc.y - g.size.h;
            g.loc.y = if above >= 0 { above } else { (h - g.size.h).max(0) };
        }
        if abs.x + g.size.w > w {
            g.loc.x = (w - g.size.w).max(0);
        }
        g.loc.x = g.loc.x.max(0);
        g
    }
}

impl SeatHandler for St {
    type KeyboardFocus = WlSurface;
    type PointerFocus = WlSurface;
    type TouchFocus = WlSurface;
    fn seat_state(&mut self) -> &mut SeatState<St> {
        &mut self.seat_state
    }
}

impl OutputHandler for St {}

impl SelectionHandler for St {
    type SelectionUserData = ();
}
impl DataDeviceHandler for St {
    fn data_device_state(&self) -> &DataDeviceState {
        &self.data_device
    }
}
impl ClientDndGrabHandler for St {}
impl ServerDndGrabHandler for St {}

delegate_compositor!(St);
delegate_shm!(St);
delegate_xdg_shell!(St);
delegate_seat!(St);
delegate_output!(St);
delegate_data_device!(St);

// ---- text-input-v3 (only what tells "a text field has focus" and delivers text)

impl GlobalDispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for St {
    fn bind(
        _: &mut St,
        _: &DisplayHandle,
        _: &Client,
        r: New<zwp_text_input_manager_v3::ZwpTextInputManagerV3>,
        _: &(),
        init: &mut DataInit<'_, St>,
    ) {
        init.init(r, ());
    }
}

impl Dispatch<zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()> for St {
    fn request(
        st: &mut St,
        _: &Client,
        _: &zwp_text_input_manager_v3::ZwpTextInputManagerV3,
        req: zwp_text_input_manager_v3::Request,
        _: &(),
        _: &DisplayHandle,
        init: &mut DataInit<'_, St>,
    ) {
        if let zwp_text_input_manager_v3::Request::GetTextInput { id, .. } = req {
            let t = init.init(id, ());
            if let Some(s) = st.keyboard.current_focus() {
                if t.id().same_client_as(&s.id()) {
                    t.enter(&s);
                }
            }
            st.ti.insert(t.id(), TextInput::default());
            st.text_inputs.push(t);
        }
    }
}

impl Dispatch<zwp_text_input_v3::ZwpTextInputV3, ()> for St {
    fn request(
        st: &mut St,
        _: &Client,
        r: &zwp_text_input_v3::ZwpTextInputV3,
        req: zwp_text_input_v3::Request,
        _: &(),
        _: &DisplayHandle,
        _: &mut DataInit<'_, St>,
    ) {
        use zwp_text_input_v3::Request;
        let Some(t) = st.ti.get_mut(&r.id()) else { return };
        match req {
            Request::Enable => t.pending = Some(true),
            Request::Disable => t.pending = Some(false),
            Request::Commit => {
                t.serial += 1;
                if let Some(e) = t.pending.take() {
                    t.enabled = e;
                }
                st.set_editing();
            }
            Request::Destroy => {
                st.ti.remove(&r.id());
                st.text_inputs.retain(|x| x != r);
                st.set_editing();
            }
            _ => {}
        }
    }
    fn destroyed(st: &mut St, _: ClientId, r: &zwp_text_input_v3::ZwpTextInputV3, _: &()) {
        st.ti.remove(&r.id());
        st.text_inputs.retain(|x| x != r);
        st.set_editing();
    }
}

/// Starts the compositor on its own thread. Returns the socket name (for WAYLAND_DISPLAY) and the command sender.
pub fn spawn(
    size: (i32, i32),
    out: impl FnMut(Out) + Send + 'static,
) -> std::io::Result<(String, Sender<Cmd>)> {
    let (tx, rx): (Sender<Cmd>, Channel<Cmd>) = channel();
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<std::io::Result<String>>();
    std::thread::Builder::new().name("web-compositor".into()).spawn(move || {
        if let Err(e) = run(size, Box::new(out), rx, &ready_tx) {
            let _ = ready_tx.send(Err(std::io::Error::other(e)));
        }
    })?;
    let name = ready_rx.recv().map_err(|_| std::io::Error::other("compositor thread died"))??;
    Ok((name, tx))
}

fn run(
    size: (i32, i32),
    out: Box<dyn FnMut(Out) + Send>,
    rx: Channel<Cmd>,
    ready: &std::sync::mpsc::Sender<std::io::Result<String>>,
) -> Result<(), String> {
    let mut lp: EventLoop<St> = EventLoop::try_new().map_err(|e| e.to_string())?;
    let display: Display<St> = Display::new().map_err(|e| e.to_string())?;
    let dh = display.handle();

    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let name = format!(
        "taunus-web-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    );
    let socket = ListeningSocketSource::with_name(&name).map_err(|e| e.to_string())?;
    lp.handle()
        .insert_source(socket, |stream, _, st: &mut St| {
            if let Err(e) = st.dh.insert_client(stream, Arc::new(ClientState::default())) {
                eprintln!("taunus-browser: client: {e}");
            }
        })
        .map_err(|e| e.to_string())?;
    lp.handle()
        .insert_source(Generic::new(display, Interest::READ, CMode::Level), |_, d, st: &mut St| {
            unsafe {
                d.get_mut().dispatch_clients(st).unwrap();
            }
            Ok(PostAction::Continue)
        })
        .map_err(|e| e.to_string())?;
    lp.handle()
        .insert_source(rx, |ev, _, st: &mut St| match ev {
            ChEvent::Msg(c) => st.cmd(c),
            ChEvent::Closed => st.quit = true,
        })
        .map_err(|e| e.to_string())?;

    let compositor = CompositorState::new::<St>(&dh);
    let xdg = XdgShellState::new::<St>(&dh);
    let shm = ShmState::new::<St>(&dh, vec![]);
    let output_state = OutputManagerState::new_with_xdg_output::<St>(&dh);
    let data_device = DataDeviceState::new::<St>(&dh);
    let mut seat_state = SeatState::new();
    let mut seat = seat_state.new_wl_seat(&dh, "seat0");
    let keyboard =
        seat.add_keyboard(Default::default(), 400, 30).map_err(|e| format!("keyboard: {e:?}"))?;
    let pointer = seat.add_pointer();
    let touch = seat.add_touch();
    dh.create_global::<St, zwp_text_input_manager_v3::ZwpTextInputManagerV3, ()>(1, ());

    let output = Output::new(
        "web".into(),
        PhysicalProperties {
            size: (0, 0).into(),
            subpixel: Subpixel::Unknown,
            make: "Taunus".into(),
            model: "WebView".into(),
        },
    );
    output.create_global::<St>(&dh);
    let mode = Mode { size: size.into(), refresh: 60_000 };
    output.change_current_state(
        Some(mode),
        Some(Transform::Normal),
        Some(Scale::Integer(1)),
        Some((0, 0).into()),
    );
    output.set_preferred(mode);

    let mut st = St {
        dh: dh.clone(),
        compositor,
        xdg,
        shm,
        seat_state,
        _output_state: output_state,
        data_device,
        output,
        seat,
        keyboard: keyboard.clone(),
        pointer,
        touch,
        size,
        toplevel: None,
        popups: vec![],
        popup_at: vec![],
        callbacks: vec![],
        dirty: false,
        waiting: None,
        text_inputs: vec![],
        ti: HashMap::new(),
        editing: false,
        touching: None,
        start: Instant::now(),
        out,
        quit: false,
    };
    // the on-screen keyboard's layout: what taunus_kbd::keys_for answers for
    if let Err(e) = keyboard.set_keymap_from_string(&mut st, taunus_kbd::KEYMAP.to_string()) {
        eprintln!("taunus-browser: keymap: {e:?}");
    }
    let _ = &st.seat;
    let _ = ready.send(Ok(name));

    while !st.quit {
        // asleep until something happens, except while a picture waits for "shown"
        let wake = st.waiting.map(|_| Duration::from_millis(50));
        lp.dispatch(wake, &mut st).map_err(|e| e.to_string())?;
        // a host that never says "shown" (hidden window) must not stall the page forever
        if st.waiting.is_some_and(|t| t.elapsed() > Duration::from_millis(250)) {
            st.cmd(Cmd::Shown);
        }
        if st.dirty && st.waiting.is_none() {
            st.compose();
        }
        let _ = st.dh.flush_clients();
    }
    Ok(())
}
