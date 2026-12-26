//! Installing the Slint platform ([`init`]) and what all windows share.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::error::Error;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use sctk::compositor::CompositorState;
use sctk::output::OutputState;
use sctk::registry::RegistryState;
use sctk::seat::SeatState;
use slint::platform::{EventLoopProxy, WindowAdapter};
use slint::PlatformError;
use smithay_client_toolkit as sctk;
use wayland_client::globals::registry_queue_init;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, EventQueue, QueueHandle};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::ZwlrLayerShellV1;

use crate::gl::EglShared;
use crate::loop_proxy::{Calls, LoopProxy};
use crate::seat::NO_INPUT;
use crate::spec::next_spec;
use crate::state::State;
use crate::window::Layer;

thread_local! {
    static SHARED: RefCell<Option<Rc<Shared>>> = const { RefCell::new(None) };
}

pub(crate) fn shared() -> Rc<Shared> {
    SHARED.with(|s| s.borrow().clone()).expect("taunus_wl::init() not called")
}

/// Size of the (first) output in pixels, once known.
pub fn screen_size() -> Option<(u32, u32)> {
    shared().screen.get()
}

/// Like [`init`], but nothing the compositor sends as touch, pointer or keys reaches a window
/// (no seat is bound): a program that reads its own input devices (taunus-pinpad) cannot be driven
/// by another client's fake input.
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

pub(crate) struct Shared {
    pub(crate) conn: Connection,
    pub(crate) qh: QueueHandle<State>,
    pub(crate) compositor: CompositorState,
    pub(crate) layer_shell: ZwlrLayerShellV1,
    pub(crate) egl: Rc<EglShared>,
    pub(crate) windows: RefCell<Vec<Weak<Layer>>>,
    pub(crate) calls: Calls,
    pub(crate) wake: i32,
    pub(crate) quit: Arc<std::sync::atomic::AtomicBool>,
    pub(crate) screen: Cell<Option<(u32, u32)>>,
    pub(crate) start: Instant,
}

impl Shared {
    pub(crate) fn windows(&self) -> Vec<Rc<Layer>> {
        let mut v = self.windows.borrow_mut();
        v.retain(|w| w.strong_count() > 0);
        v.iter().filter_map(Weak::upgrade).collect()
    }
    pub(crate) fn find(&self, s: &WlSurface) -> Option<Rc<Layer>> {
        self.windows().into_iter().find(|w| w.wl_surface() == s)
    }
}

pub(crate) struct WlPlatform {
    pub(crate) shared: Rc<Shared>,
    pub(crate) queue: RefCell<EventQueue<State>>,
    pub(crate) state: RefCell<State>,
}

impl slint::platform::Platform for WlPlatform {
    fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
        let adapter = Layer::create(&self.shared, next_spec())?;
        self.shared.windows.borrow_mut().push(Rc::downgrade(&adapter));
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
        self.run()
    }
}
