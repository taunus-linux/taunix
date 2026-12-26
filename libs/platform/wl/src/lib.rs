//! Slint platform for the Taunus shell: every Slint window is a wlr-layer-shell surface.
//!
//! Rendering: EGL (libEGL loaded at runtime) + Slint's FemtoVG OpenGL renderer, one context per
//! surface, paced by wl_surface frame callbacks. Input: touch and pointer go to Slint as pointer
//! events (first finger); a window can take raw multi-touch with [`Layer::set_touch_handler`]. Keys go to the
//! surface with keyboard focus (`keyboard.rs`).
//!
//! ```ignore
//! taunus_wl::init()?;
//! let pill = taunus_wl::with_layer(LayerSpec { .. }, || Pill::new())?;
//! pill.show()?;
//! slint::run_event_loop()?;
//! ```
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::ffi::{c_void, CStr};
use std::num::NonZeroU32;
use std::os::fd::{AsFd, AsRawFd};
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use khronos_egl as egl;
use sctk::compositor::{CompositorHandler, CompositorState};
use sctk::output::{OutputHandler, OutputState};
use sctk::registry::{ProvidesRegistryState, RegistryState};
use sctk::seat::pointer::{PointerEvent, PointerEventKind, PointerHandler};
use sctk::seat::touch::TouchHandler;
use sctk::seat::{Capability, SeatHandler, SeatState};
use slint::platform::femtovg_renderer::{FemtoVGRenderer, OpenGLInterface};
use slint::platform::{EventLoopProxy, PointerEventButton, WindowAdapter, WindowEvent};
use slint::{LogicalPosition, PhysicalSize, PlatformError};
use smithay_client_toolkit as sctk;
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::{
    wl_output, wl_pointer, wl_seat, wl_surface::WlSurface, wl_touch::WlTouch,
};
use wayland_client::{Connection, EventQueue, Proxy, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{self, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};

pub use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer as LayerKind};

mod keyboard;
pub use keyboard::{dispatch_key, set_key_filter, set_pointer_hook, KeyEv, KeyKind};

type Egl = egl::DynamicInstance<egl::EGL1_4>;
type BoxErr = Box<dyn Error + Send + Sync>;

/// How a window is placed. `size` 0 on an axis = stretch between the anchors on that axis.
#[derive(Clone, Debug)]
pub struct LayerSpec {
    pub layer: LayerKind,
    pub anchor: Anchor,
    pub size: (u32, u32),
    pub exclusive: i32,
    pub keyboard: KeyboardInteractivity,
    /// top, right, bottom, left
    pub margin: (i32, i32, i32, i32),
    pub namespace: &'static str,
}

impl Default for LayerSpec {
    fn default() -> Self {
        LayerSpec {
            layer: LayerKind::Overlay,
            anchor: Anchor::all(),
            size: (0, 0),
            exclusive: -1,
            keyboard: KeyboardInteractivity::None,
            margin: (0, 0, 0, 0),
            namespace: "taunus",
        }
    }
}

/// Raw touch for windows that track several fingers themselves (the on-screen keyboard).
#[derive(Clone, Copy, Debug)]
pub enum Touch {
    Down { id: i32, x: f32, y: f32 },
    Move { id: i32, x: f32, y: f32 },
    Up { id: i32 },
    Cancel,
}

thread_local! {
    static TRACE: bool = std::env::var_os("TAUNUS_WL_TRACE").is_some();
    static SHARED: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
    static NEXT_SPEC: RefCell<Option<LayerSpec>> = const { RefCell::new(None) };
}

fn shared() -> Rc<Shared> {
    SHARED.with(|s| s.borrow().clone()).expect("taunus_wl::init() not called")
}

/// Create Slint windows inside `f` as layer surfaces placed by `spec`.
pub fn with_layer<R>(spec: LayerSpec, f: impl FnOnce() -> R) -> R {
    NEXT_SPEC.with(|n| *n.borrow_mut() = Some(spec));
    let r = f();
    NEXT_SPEC.with(|n| n.borrow_mut().take());
    r
}

/// The layer surface behind a Slint window created by this platform.
pub fn layer(window: &slint::Window) -> Option<Rc<Layer>> {
    shared().windows().into_iter().find(|w| std::ptr::eq(w.window(), window))
}

static FRAMES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static RENDER_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Total time spent in render() (incl. swap), microseconds.
pub fn render_us() -> u64 {
    RENDER_US.load(std::sync::atomic::Ordering::Relaxed)
}

/// Frames rendered by all windows so far (for FPS measurement).
pub fn frame_count() -> u64 {
    FRAMES.load(std::sync::atomic::Ordering::Relaxed)
}

/// Size of the (first) output in pixels, once known.
pub fn screen_size() -> Option<(u32, u32)> {
    shared().screen.get()
}

/// Set by [`init_isolated`]: no seat is used.
static NO_INPUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Like [`init`], but nothing the compositor sends as touch, pointer or keys reaches a window (no seat is bound):
/// a program that reads its own input devices (taunus-pinpad) cannot be driven by another client's fake input.
pub fn init_isolated() -> Result<(), Box<dyn Error>> {
    NO_INPUT.store(true, std::sync::atomic::Ordering::Relaxed);
    init()
}

/// Install the platform. Call once, before creating any Slint component.
pub fn init() -> Result<(), Box<dyn Error>> {
    let conn = Connection::connect_to_env()?;
    let (globals, queue) = registry_queue_init::<State>(&conn)?;
    let qh = queue.handle();
    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell: ZwlrLayerShellV1 = globals.bind(&qh, 1..=4, ())?;

    let egl = Rc::new(EglShared::new(&conn)?);
    let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
    if wake < 0 {
        return Err("eventfd failed".into());
    }
    let sh = Rc::new(Shared {
        conn: conn.clone(),
        qh: qh.clone(),
        compositor,
        layer_shell,
        egl,
        windows: RefCell::new(Vec::new()),
        calls: Arc::new(Mutex::new(Vec::new())),
        wake,
        quit: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        screen: Cell::new(None),
        start: Instant::now(),
    });
    SHARED.with(|s| *s.borrow_mut() = Some(sh.clone()));
    let state = State {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &qh),
        seats: SeatState::new(&globals, &qh),
        shared: sh.clone(),
        touch: None,
        pointer: None,
        kbd: Default::default(),
        touches: HashMap::new(),
        pointer_on: None,
        pointer_pos: (0.0, 0.0),
        pointer_held: false,
    };
    slint::platform::set_platform(Box::new(WlPlatform {
        shared: sh,
        queue: RefCell::new(queue),
        state: RefCell::new(state),
    }))
    .map_err(|e| format!("set_platform: {e:?}"))?;
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// EGL

struct EglShared {
    egl: Egl,
    display: egl::Display,
    config: egl::Config,
    gles3: bool,
}

impl EglShared {
    fn new(conn: &Connection) -> Result<Self, Box<dyn Error>> {
        let egl = unsafe { Egl::load_required_from_filename("libEGL.so.1") }
            .map_err(|e| format!("libEGL: {e}"))?;
        let dpy_ptr = conn.backend().display_ptr() as *mut c_void;
        let display =
            unsafe { egl.get_display(dpy_ptr as egl::NativeDisplayType) }.ok_or("eglGetDisplay")?;
        egl.initialize(display)?;
        egl.bind_api(egl::OPENGL_ES_API)?;
        let attrs = [
            egl::SURFACE_TYPE,
            egl::WINDOW_BIT,
            egl::RENDERABLE_TYPE,
            egl::OPENGL_ES2_BIT,
            egl::RED_SIZE,
            8,
            egl::GREEN_SIZE,
            8,
            egl::BLUE_SIZE,
            8,
            egl::ALPHA_SIZE,
            8,
            egl::STENCIL_SIZE,
            8,
            egl::NONE,
        ];
        let config = egl.choose_first_config(display, &attrs)?.ok_or("no EGL config")?;
        let gles3 = egl
            .get_config_attrib(display, config, egl::RENDERABLE_TYPE)
            .map(|t| t & 0x40 != 0)
            .unwrap_or(false);
        Ok(EglShared { egl, display, config, gles3 })
    }
}

struct GlContext {
    egl: Rc<EglShared>,
    surface: egl::Surface,
    context: egl::Context,
    wl_egl: wayland_egl::WlEglSurface,
    wl: WlSurface,
    qh: QueueHandle<State>,
}

impl GlContext {
    fn new(
        egl: Rc<EglShared>,
        wl: &WlSurface,
        qh: &QueueHandle<State>,
        w: u32,
        h: u32,
    ) -> Result<Self, Box<dyn Error>> {
        let wl_egl = wayland_egl::WlEglSurface::new(wl.id(), w.max(1) as i32, h.max(1) as i32)?;
        let e = &egl.egl;
        let surface = unsafe {
            e.create_window_surface(
                egl.display,
                egl.config,
                wl_egl.ptr() as egl::NativeWindowType,
                None,
            )?
        };
        let ver = if egl.gles3 { 3 } else { 2 };
        let context = e
            .create_context(
                egl.display,
                egl.config,
                None,
                &[egl::CONTEXT_CLIENT_VERSION, ver, egl::NONE],
            )
            .or_else(|_| {
                e.create_context(
                    egl.display,
                    egl.config,
                    None,
                    &[egl::CONTEXT_CLIENT_VERSION, 2, egl::NONE],
                )
            })?;
        e.make_current(egl.display, Some(surface), Some(surface), Some(context))?;
        // Interval 0: we pace with our own frame callbacks. With 1, every swap leaves a Mesa throttle callback
        // that the next swap waits for, whatever the interval is by then; a covered (home under an app) or
        // unmapped surface never gets it, and the whole shell hangs in eglSwapBuffers (then labwc drops us).
        // TAUNUS_WL_VSYNC=1 turns Mesa's throttling back on for experiments.
        e.swap_interval(
            egl.display,
            if std::env::var("TAUNUS_WL_VSYNC").as_deref() == Ok("1") { 1 } else { 0 },
        )?;
        Ok(GlContext { egl, surface, context, wl_egl, wl: wl.clone(), qh: qh.clone() })
    }
}

unsafe impl OpenGLInterface for GlContext {
    fn ensure_current(&self) -> Result<(), BoxErr> {
        let e = &self.egl;
        e.egl.make_current(
            e.display,
            Some(self.surface),
            Some(self.surface),
            Some(self.context),
        )?;
        Ok(())
    }
    fn swap_buffers(&self) -> Result<(), BoxErr> {
        self.wl.frame(&self.qh, self.wl.clone()); // part of the commit that eglSwapBuffers does
        self.egl.egl.swap_buffers(self.egl.display, self.surface)?;
        Ok(())
    }
    fn resize(&self, width: NonZeroU32, height: NonZeroU32) -> Result<(), BoxErr> {
        self.wl_egl.resize(width.get() as i32, height.get() as i32, 0, 0);
        Ok(())
    }
    fn get_proc_address(&self, name: &CStr) -> *const c_void {
        name.to_str()
            .ok()
            .and_then(|n| self.egl.egl.get_proc_address(n))
            .map_or(std::ptr::null(), |f| f as *const c_void)
    }
}

impl Drop for GlContext {
    fn drop(&mut self) {
        let e = &self.egl;
        let _ = e.egl.make_current(e.display, None, None, None);
        let _ = e.egl.destroy_surface(e.display, self.surface);
        let _ = e.egl.destroy_context(e.display, self.context);
    }
}

// ---------------------------------------------------------------------------------------------
// windows

/// A layer surface carrying one Slint window.
pub struct Layer {
    window: slint::Window,
    renderer: FemtoVGRenderer,
    layer: ZwlrLayerSurfaceV1,
    wl: WlSurface,
    /// unmaps whose wl_display.sync has not come back: configures sent before the compositor saw the
    /// unmap are stale (it forgot their serials), acking one is a protocol error that kills the connection
    stale: Cell<u32>,
    spec: RefCell<LayerSpec>,
    size: Cell<(u32, u32)>,
    configured: Cell<bool>,
    visible: Cell<bool>,
    mapped: Cell<bool>,
    needs_redraw: Cell<bool>,
    frame_pending: Cell<Option<Instant>>,
    touch_handler: RefCell<Option<Box<dyn FnMut(Touch)>>>,
    key_handler: RefCell<Option<Box<dyn FnMut(&KeyEv) -> bool>>>,
    active_handler: RefCell<Option<Box<dyn FnMut(bool)>>>,
}

impl Layer {
    pub fn wl_surface(&self) -> &WlSurface {
        &self.wl
    }
    pub fn spec(&self) -> LayerSpec {
        self.spec.borrow().clone()
    }
    /// Change placement (anchor, size, margin, exclusive zone, keyboard, layer) at runtime.
    pub fn update(&self, f: impl FnOnce(&mut LayerSpec)) {
        let mut s = self.spec.borrow_mut();
        f(&mut s);
        apply_spec(&self.layer, &s);
        drop(s);
        self.wl.commit();
        self.request_redraw();
    }
    /// Only these rectangles (x, y, w, h) take input; `None` = the whole surface, `Some(&[])` = none.
    pub fn set_input_region(&self, rects: Option<&[(i32, i32, i32, i32)]>) {
        let sh = shared();
        match rects {
            None => self.wl_surface().set_input_region(None),
            Some(rects) => {
                if let Ok(region) = sctk::compositor::Region::new(&sh.compositor) {
                    for &(x, y, w, h) in rects {
                        region.add(x, y, w, h);
                    }
                    self.wl_surface().set_input_region(Some(region.wl_region()));
                }
            }
        }
        self.wl_surface().commit();
    }
    /// Take raw multi-touch instead of pointer emulation for this window.
    pub fn set_touch_handler(&self, f: impl FnMut(Touch) + 'static) {
        *self.touch_handler.borrow_mut() = Some(Box::new(f));
    }
    /// It has drawn a frame since it was last shown (the compositor has a picture of it).
    /// Keys reach this first while the surface has keyboard focus; `true` = handled (Slint never sees it).
    pub fn set_key_handler(&self, f: impl FnMut(&KeyEv) -> bool + 'static) {
        *self.key_handler.borrow_mut() = Some(Box::new(f));
    }
    /// Keyboard focus came or went; without a handler the window gets `WindowActiveChanged`.
    pub fn set_active_handler(&self, f: impl FnMut(bool) + 'static) {
        *self.active_handler.borrow_mut() = Some(Box::new(f));
    }
    fn handle_key(&self, ev: &KeyEv) -> bool {
        // taken out while it runs: it may forward to another surface or replace itself
        let Some(mut h) = self.key_handler.borrow_mut().take() else { return false };
        let r = h(ev);
        self.key_handler.borrow_mut().get_or_insert(h);
        r
    }
    fn set_active(&self, on: bool) {
        // not in the match head: its borrow would last the whole match
        let h = self.active_handler.borrow_mut().take();
        match h {
            Some(mut h) => {
                h(on);
                self.active_handler.borrow_mut().get_or_insert(h);
            }
            None => self.window.dispatch_event(WindowEvent::WindowActiveChanged(on)),
        }
    }
    pub fn drawn(&self) -> bool {
        self.mapped.get()
    }
    pub fn size_px(&self) -> (u32, u32) {
        self.size.get()
    }

    fn render(&self) {
        let t = Instant::now();
        if TRACE.with(|t| *t) {
            eprintln!("taunus-wl: render");
        }
        let r = self.renderer.render();
        RENDER_US.fetch_add(t.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
        if r.is_err() {
            eprintln!("taunus-wl: render failed");
        }
        FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.mapped.set(true);
        self.frame_pending.set(Some(Instant::now()));
        if self.window.has_active_animations() {
            self.needs_redraw.set(true);
        }
    }

    fn configure(&self, w: u32, h: u32) {
        let spec = self.spec.borrow().clone();
        let w = if w == 0 { spec.size.0.max(1) } else { w };
        let h = if h == 0 { spec.size.1.max(1) } else { h };
        if self.size.get() != (w, h) {
            self.size.set((w, h));
            self.window.dispatch_event(WindowEvent::Resized {
                size: PhysicalSize::new(w, h).to_logical(1.0),
            });
        }
        self.configured.set(true);
        self.needs_redraw.set(true);
    }

    fn dispatch_touch(&self, t: Touch) -> bool {
        if let Some(h) = self.touch_handler.borrow_mut().as_mut() {
            h(t);
            return true;
        }
        false
    }
}

fn apply_spec(layer: &ZwlrLayerSurfaceV1, s: &LayerSpec) {
    if layer.version() >= 2 {
        layer.set_layer(s.layer.into());
    }
    layer.set_anchor(zwlr_layer_surface_v1::Anchor::from_bits_truncate(s.anchor.bits()));
    layer.set_size(s.size.0, s.size.1);
    layer.set_exclusive_zone(s.exclusive);
    layer.set_keyboard_interactivity(s.keyboard.into());
    layer.set_margin(s.margin.0, s.margin.1, s.margin.2, s.margin.3);
}

impl WindowAdapter for Layer {
    fn window(&self) -> &slint::Window {
        &self.window
    }
    fn size(&self) -> PhysicalSize {
        let (w, h) = self.size.get();
        PhysicalSize::new(w, h)
    }
    fn renderer(&self) -> &dyn slint::platform::Renderer {
        &self.renderer
    }
    fn request_redraw(&self) {
        self.needs_redraw.set(true);
    }
    fn set_visible(&self, visible: bool) -> Result<(), PlatformError> {
        if visible == self.visible.get() {
            return Ok(());
        }
        self.visible.set(visible);
        if visible {
            if !self.configured.get() || self.mapped.get() {
                // remapping after an unmap needs a fresh configure: commit without a buffer, with the layer
                // state set again (labwc only arranges, and so configures, when committed state changed)
                self.configured.set(false);
                self.mapped.set(false);
                apply_spec(&self.layer, &self.spec.borrow());
                self.wl.commit();
            }
            self.needs_redraw.set(true);
        } else {
            let s = self.wl_surface();
            s.attach(None, 0, 0);
            s.commit();
            let sh = shared();
            self.stale.set(self.stale.get() + 1);
            sh.conn.display().sync(&sh.qh, UnmapSync(s.clone()));
            self.mapped.set(false);
            self.configured.set(false);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// platform + event loop

struct Shared {
    conn: Connection,
    qh: QueueHandle<State>,
    compositor: CompositorState,
    layer_shell: ZwlrLayerShellV1,
    egl: Rc<EglShared>,
    windows: RefCell<Vec<Weak<Layer>>>,
    calls: Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>,
    wake: i32,
    quit: Arc<std::sync::atomic::AtomicBool>,
    screen: Cell<Option<(u32, u32)>>,
    start: Instant,
}

impl Shared {
    fn windows(&self) -> Vec<Rc<Layer>> {
        let mut v = self.windows.borrow_mut();
        v.retain(|w| w.strong_count() > 0);
        v.iter().filter_map(Weak::upgrade).collect()
    }
    fn find(&self, s: &WlSurface) -> Option<Rc<Layer>> {
        self.windows().into_iter().find(|w| w.wl_surface() == s)
    }
}

struct WlPlatform {
    shared: Rc<Shared>,
    queue: RefCell<EventQueue<State>>,
    state: RefCell<State>,
}

struct LoopProxy {
    calls: Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>,
    wake: i32,
    quit: Arc<std::sync::atomic::AtomicBool>,
}

impl LoopProxy {
    fn poke(&self) {
        let one: u64 = 1;
        unsafe { libc::write(self.wake, &one as *const u64 as *const c_void, 8) };
    }
}

impl EventLoopProxy for LoopProxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
        self.poke();
        Ok(())
    }
    fn invoke_from_event_loop(
        &self,
        event: Box<dyn FnOnce() + Send>,
    ) -> Result<(), slint::EventLoopError> {
        self.calls.lock().unwrap().push(event);
        self.poke();
        Ok(())
    }
}

impl slint::platform::Platform for WlPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let sh = &self.shared;
        let spec = NEXT_SPEC.with(|n| n.borrow().clone()).unwrap_or_default();
        let wl = sh.compositor.create_surface(&sh.qh);
        let layer = sh.layer_shell.get_layer_surface(
            &wl,
            None,
            spec.layer.into(),
            spec.namespace.into(),
            &sh.qh,
            wl.clone(),
        );
        apply_spec(&layer, &spec);
        wl.commit();
        let (w, h) = (spec.size.0.max(1), spec.size.1.max(1));
        let gl = GlContext::new(sh.egl.clone(), &wl, &sh.qh, w, h)
            .map_err(|e| PlatformError::Other(format!("EGL: {e}")))?;
        let renderer = FemtoVGRenderer::new(gl)?;
        let adapter = Rc::<Layer>::new_cyclic(|weak| {
            let window = slint::Window::new(weak.clone() as Weak<dyn WindowAdapter>);
            Layer {
                window,
                renderer,
                layer,
                wl: wl.clone(),
                stale: Cell::new(0),
                spec: RefCell::new(spec),
                size: Cell::new((w, h)),
                configured: Cell::new(false),
                visible: Cell::new(false),
                mapped: Cell::new(false),
                needs_redraw: Cell::new(true),
                frame_pending: Cell::new(None),
                touch_handler: RefCell::new(None),
                key_handler: RefCell::new(None),
                active_handler: RefCell::new(None),
            }
        });
        sh.windows.borrow_mut().push(Rc::downgrade(&adapter));
        Ok(adapter)
    }

    fn duration_since_start(&self) -> Duration {
        self.shared.start.elapsed()
    }

    fn new_event_loop_proxy(&self) -> Option<Box<dyn EventLoopProxy>> {
        let sh = &self.shared;
        Some(Box::new(LoopProxy { calls: sh.calls.clone(), wake: sh.wake, quit: sh.quit.clone() }))
    }

    fn run_event_loop(&self) -> Result<(), PlatformError> {
        let sh = self.shared.clone();
        let mut queue = self.queue.borrow_mut();
        let err = |e: &dyn std::fmt::Display| PlatformError::Other(format!("wayland: {e}"));
        sh.quit.store(false, std::sync::atomic::Ordering::SeqCst);
        loop {
            slint::platform::update_timers_and_animations();
            let mut want_frame = false;
            for w in sh.windows() {
                if let Some(t) = w.frame_pending.get() {
                    if t.elapsed() > Duration::from_millis(250) {
                        w.frame_pending.set(None); // compositor skipped the callback (hidden surface)
                    }
                }
                if w.visible.get() && w.configured.get() && w.needs_redraw.get() {
                    if w.frame_pending.get().is_none() {
                        w.needs_redraw.set(false);
                        w.render();
                    }
                    want_frame = true;
                }
            }
            queue.flush().map_err(|e| err(&e))?;
            queue.dispatch_pending(&mut self.state.borrow_mut()).map_err(|e| err(&e))?;
            let timeout_ms: i32 = if want_frame {
                250
            } else {
                match slint::platform::duration_until_next_timer_update() {
                    Some(d) => d.as_millis().min(i32::MAX as u128) as i32,
                    None => -1,
                }
            };
            if let Some(guard) = queue.prepare_read() {
                let fd = guard.connection_fd().as_raw_fd();
                let mut fds = [
                    libc::pollfd { fd, events: libc::POLLIN, revents: 0 },
                    libc::pollfd { fd: sh.wake, events: libc::POLLIN, revents: 0 },
                ];
                let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, timeout_ms) };
                if n > 0 && fds[0].revents & libc::POLLIN != 0 {
                    if let Err(e) = guard.read() {
                        if !matches!(e, wayland_client::backend::WaylandError::Io(ref io) if io.kind() == std::io::ErrorKind::WouldBlock)
                        {
                            return Err(err(&e));
                        }
                    }
                } else {
                    drop(guard);
                }
                if n > 0 && fds[1].revents & libc::POLLIN != 0 {
                    let mut buf = 0u64;
                    unsafe { libc::read(sh.wake, &mut buf as *mut u64 as *mut c_void, 8) };
                }
            }
            queue.dispatch_pending(&mut self.state.borrow_mut()).map_err(|e| err(&e))?;
            let calls: Vec<_> = std::mem::take(&mut *sh.calls.lock().unwrap());
            for c in calls {
                c();
            }
            if sh.quit.load(std::sync::atomic::Ordering::SeqCst) {
                return Ok(());
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// sctk dispatch state

struct State {
    registry: RegistryState,
    outputs: OutputState,
    seats: SeatState,
    shared: Rc<Shared>,
    touch: Option<WlTouch>,
    pointer: Option<wl_pointer::WlPointer>,
    kbd: keyboard::Kbd,
    /// finger id -> (surface it went down on, last position)
    touches: HashMap<i32, (WlSurface, (f64, f64))>,
    pointer_on: Option<WlSurface>,
    pointer_pos: (f64, f64),
    /// left button down on a window with a touch handler: it gets the drag as finger -1
    pointer_held: bool,
}

fn pos(p: (f64, f64)) -> LogicalPosition {
    LogicalPosition::new(p.0 as f32, p.1 as f32)
}

/// Slint calls can re-enter the platform (new windows, input regions): run them with no borrow held.
fn to_slint(win: &Rc<Layer>, ev: WindowEvent) {
    win.window.dispatch_event(ev);
}

impl CompositorHandler for State {
    fn scale_factor_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: i32,
    ) {
    }
    fn transform_changed(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: wl_output::Transform,
    ) {
    }
    fn frame(&mut self, _: &Connection, _: &QueueHandle<Self>, surface: &WlSurface, _: u32) {
        if let Some(w) = self.shared.find(surface) {
            if TRACE.with(|t| *t) {
                if let Some(t) = w.frame_pending.get() {
                    eprintln!(
                        "taunus-wl: frame done {:.1} ms after commit",
                        t.elapsed().as_secs_f64() * 1000.0
                    );
                }
            }
            w.frame_pending.set(None);
        }
    }
    fn surface_enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
    fn surface_leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlSurface,
        _: &wl_output::WlOutput,
    ) {
    }
}

impl OutputHandler for State {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }
    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        self.update_output(&self.shared.conn.clone(), &self.shared.qh.clone(), o);
    }
    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, o: wl_output::WlOutput) {
        if let Some(info) = self.outputs.info(&o) {
            if let Some((w, h)) = info.logical_size {
                self.shared.screen.set(Some((w as u32, h as u32)));
            }
        }
    }
    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl wayland_client::Dispatch<ZwlrLayerShellV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrLayerShellV1,
        _: zwlr_layer_shell_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

/// Layer surfaces carry their wl_surface. Not sctk's LayerSurface: that one acks every configure on arrival,
/// stale ones included (see `Layer::stale`).
impl wayland_client::Dispatch<ZwlrLayerSurfaceV1, WlSurface> for State {
    fn event(
        st: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        ev: zwlr_layer_surface_v1::Event,
        wl: &WlSurface,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(w) = st.shared.find(wl) else { return };
        match ev {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                if w.stale.get() > 0 {
                    return;
                }
                layer.ack_configure(serial);
                w.configure(width, height);
            }
            zwlr_layer_surface_v1::Event::Closed => {
                w.configured.set(false);
                w.mapped.set(false);
            }
            _ => {}
        }
    }
}

/// The wl_display.sync sent with an unmap: every configure from before it is in.
struct UnmapSync(WlSurface);

impl wayland_client::Dispatch<WlCallback, UnmapSync> for State {
    fn event(
        st: &mut Self,
        _: &WlCallback,
        ev: wl_callback::Event,
        UnmapSync(wl): &UnmapSync,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_callback::Event::Done { .. } = ev {
            if let Some(w) = st.shared.find(wl) {
                w.stale.set(w.stale.get().saturating_sub(1));
            }
        }
    }
}

impl SeatHandler for State {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seats
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        seat: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if NO_INPUT.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if cap == Capability::Touch && self.touch.is_none() {
            self.touch = self.seats.get_touch(qh, &seat).ok();
        }
        if cap == Capability::Pointer && self.pointer.is_none() {
            self.pointer = self.seats.get_pointer(qh, &seat).ok();
        }
        if cap == Capability::Keyboard && self.kbd.kb.is_none() {
            self.kbd.kb = Some(seat.get_keyboard(qh, ()));
        }
    }
    fn remove_capability(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: wl_seat::WlSeat,
        cap: Capability,
    ) {
        if cap == Capability::Touch {
            if let Some(t) = self.touch.take() {
                t.release();
            }
        }
        if cap == Capability::Keyboard {
            self.kbd.release();
        }
        if cap == Capability::Pointer {
            if let Some(p) = self.pointer.take() {
                p.release();
            }
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl TouchHandler for State {
    fn down(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: u32,
        _: u32,
        surface: WlSurface,
        id: i32,
        p: (f64, f64),
    ) {
        let Some(w) = self.shared.find(&surface) else { return };
        let first = self.touches.values().all(|(s, _)| s != &surface);
        self.touches.insert(id, (surface, p));
        if first {
            keyboard::pointer_down(&w.window, pos(p));
        }
        if w.dispatch_touch(Touch::Down { id, x: p.0 as f32, y: p.1 as f32 }) || !first {
            return;
        }
        to_slint(&w, WindowEvent::PointerMoved { position: pos(p) });
        to_slint(
            &w,
            WindowEvent::PointerPressed { position: pos(p), button: PointerEventButton::Left },
        );
    }
    fn up(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: u32, _: u32, id: i32) {
        let Some((surface, p)) = self.touches.remove(&id) else { return };
        let Some(w) = self.shared.find(&surface) else { return };
        if w.dispatch_touch(Touch::Up { id }) {
            return;
        }
        if self.touches.values().all(|(s, _)| s != &surface) {
            to_slint(
                &w,
                WindowEvent::PointerReleased { position: pos(p), button: PointerEventButton::Left },
            );
            to_slint(&w, WindowEvent::PointerExited);
        }
    }
    fn motion(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: u32,
        id: i32,
        p: (f64, f64),
    ) {
        let Some(entry) = self.touches.get_mut(&id) else { return };
        entry.1 = p;
        let surface = entry.0.clone();
        let Some(w) = self.shared.find(&surface) else { return };
        if w.dispatch_touch(Touch::Move { id, x: p.0 as f32, y: p.1 as f32 }) {
            return;
        }
        // only the oldest finger on a surface drives the pointer
        let lead = self.touches.iter().filter(|(_, (s, _))| s == &surface).map(|(i, _)| *i).min();
        if lead == Some(id) {
            to_slint(&w, WindowEvent::PointerMoved { position: pos(p) });
        }
    }
    fn shape(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &WlTouch,
        _: i32,
        _: f64,
        _: f64,
    ) {
    }
    fn orientation(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch, _: i32, _: f64) {}
    fn cancel(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &WlTouch) {
        let touched: Vec<_> = self.touches.drain().map(|(_, (s, _))| s).collect();
        for s in touched {
            if let Some(w) = self.shared.find(&s) {
                if !w.dispatch_touch(Touch::Cancel) {
                    to_slint(&w, WindowEvent::PointerExited);
                }
            }
        }
    }
}

impl PointerHandler for State {
    fn pointer_frame(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        for ev in events {
            let Some(w) = self.shared.find(&ev.surface) else { continue };
            let p = pos(ev.position);
            if matches!(ev.kind, PointerEventKind::Press { .. }) {
                keyboard::pointer_down(&w.window, p);
            }
            match ev.kind {
                PointerEventKind::Enter { .. } => {
                    self.pointer_on = Some(ev.surface.clone());
                    to_slint(&w, WindowEvent::PointerMoved { position: p });
                }
                PointerEventKind::Leave { .. } => {
                    self.pointer_on = None;
                    to_slint(&w, WindowEvent::PointerExited);
                }
                PointerEventKind::Motion { .. } => {
                    self.pointer_pos = ev.position;
                    if self.pointer_held && w.dispatch_touch(Touch::Move { id: -1, x: p.x, y: p.y })
                    {
                        continue;
                    }
                    to_slint(&w, WindowEvent::PointerMoved { position: p });
                }
                PointerEventKind::Press { button: 0x110, .. }
                    if w.dispatch_touch(Touch::Down { id: -1, x: p.x, y: p.y }) =>
                {
                    self.pointer_held = true;
                }
                PointerEventKind::Release { button: 0x110, .. } if self.pointer_held => {
                    self.pointer_held = false;
                    w.dispatch_touch(Touch::Up { id: -1 });
                }
                PointerEventKind::Press { button, .. }
                | PointerEventKind::Release { button, .. } => {
                    let b = match button {
                        0x110 => PointerEventButton::Left,
                        0x111 => PointerEventButton::Right,
                        0x112 => PointerEventButton::Middle,
                        _ => PointerEventButton::Other,
                    };
                    let e = if matches!(ev.kind, PointerEventKind::Press { .. }) {
                        WindowEvent::PointerPressed { position: p, button: b }
                    } else {
                        WindowEvent::PointerReleased { position: p, button: b }
                    };
                    to_slint(&w, e);
                }
                PointerEventKind::Axis { vertical, horizontal, .. } => {
                    to_slint(
                        &w,
                        WindowEvent::PointerScrolled {
                            position: p,
                            delta_x: -horizontal.absolute as f32,
                            delta_y: -vertical.absolute as f32,
                        },
                    );
                }
            }
        }
    }
}

impl ProvidesRegistryState for State {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }
    sctk::registry_handlers![OutputState, SeatState];
}

sctk::delegate_compositor!(State);
sctk::delegate_output!(State);
sctk::delegate_seat!(State);
sctk::delegate_touch!(State);
sctk::delegate_pointer!(State);
sctk::delegate_registry!(State);

#[allow(dead_code)]
fn _assert_fd(c: &Connection) -> i32 {
    c.as_fd().as_raw_fd()
}
