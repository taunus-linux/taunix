//! Wayland connection shared by the input injectors: seat, output size, and the (ignored) events
//! of the virtual pointer / keyboard objects.
use wayland_client::globals::{registry_queue_init, GlobalList, GlobalListContents};
use wayland_client::protocol::{wl_output, wl_registry, wl_seat};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::{
    zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1,
    zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1,
};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

/// Milliseconds since the first call: the timestamp base for injected events.
pub fn millis() -> u32 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u32
}

pub struct State {
    size: Option<(i32, i32)>,
    /// the output is rotated by 90/270 degrees: the pointer's coordinate space is the mode with
    /// width and height swapped
    rotated: bool,
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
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

impl Dispatch<wl_output::WlOutput, ()> for State {
    fn event(
        s: &mut Self,
        _: &wl_output::WlOutput,
        ev: wl_output::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_output::Event::Mode { width, height, .. } => {
                s.size.get_or_insert((width, height));
            }
            wl_output::Event::Geometry { transform, .. } => {
                use wl_output::Transform;
                s.rotated = matches!(
                    transform,
                    wayland_client::WEnum::Value(
                        Transform::_90
                            | Transform::_270
                            | Transform::Flipped90
                            | Transform::Flipped270
                    )
                );
            }
            _ => {}
        }
    }
}

macro_rules! ignore_events {
    ($($t:ty),* $(,)?) => {$(
        impl Dispatch<$t, ()> for State {
            fn event(
                _: &mut Self,
                _: &$t,
                _: <$t as Proxy>::Event,
                _: &(),
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}
ignore_events!(
    wl_seat::WlSeat,
    ZwlrVirtualPointerManagerV1,
    ZwlrVirtualPointerV1,
    ZwpVirtualKeyboardManagerV1,
    ZwpVirtualKeyboardV1
);

/// A connected session: the output size is known after `connect`.
pub struct Wl {
    pub conn: Connection,
    pub queue: EventQueue<State>,
    pub state: State,
    pub qh: QueueHandle<State>,
    pub globals: GlobalList,
    pub seat: wl_seat::WlSeat,
    /// size of the pointer's coordinate space (landscape, as the screen is used)
    pub size: (u32, u32),
}

impl Wl {
    pub fn connect() -> Result<Wl, String> {
        let conn = Connection::connect_to_env().map_err(|e| format!("no Wayland session: {e}"))?;
        let (globals, mut queue) =
            registry_queue_init::<State>(&conn).map_err(|e| e.to_string())?;
        let qh = queue.handle();
        let mut state = State { size: None, rotated: false };
        let seat: wl_seat::WlSeat = globals.bind(&qh, 1..=1, ()).map_err(|_| "no wl_seat")?;
        let _output: Option<wl_output::WlOutput> = globals.bind(&qh, 1..=2, ()).ok();
        queue.roundtrip(&mut state).map_err(|e| e.to_string())?;
        let (mut w, mut h) = state.size.unwrap_or((1280, 800));
        if state.rotated {
            // a turned output (the profile's display.rotation): the mode is the panel's, not what
            // the user sees
            (w, h) = (h, w);
        }
        Ok(Wl { conn, queue, state, qh, globals, seat, size: (w as u32, h as u32) })
    }

    pub fn pointer_manager(&self) -> Result<ZwlrVirtualPointerManagerV1, String> {
        self.globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|_| "compositor has no wlr-virtual-pointer support".to_string())
    }

    pub fn keyboard_manager(&self) -> Result<ZwpVirtualKeyboardManagerV1, String> {
        self.globals
            .bind(&self.qh, 1..=1, ())
            .map_err(|_| "compositor has no virtual-keyboard support".to_string())
    }

    pub fn roundtrip(&mut self) -> Result<(), String> {
        self.queue.roundtrip(&mut self.state).map(|_| ()).map_err(|e| e.to_string())
    }
}
