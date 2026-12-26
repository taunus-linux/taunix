//! The compositor's thread: sets up the display and runs its event loop.
use super::state::{ClientState, St};
use super::{Cmd, Out};
use smithay::input::SeatState;
use smithay::output::{Mode, Output, PhysicalProperties, Scale, Subpixel};
use smithay::reexports::calloop::channel::{channel, Channel, Event as ChEvent, Sender};
use smithay::reexports::calloop::generic::Generic;
use smithay::reexports::calloop::{EventLoop, Interest, Mode as CMode, PostAction};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::zwp_text_input_manager_v3;
use smithay::reexports::wayland_server::Display;
use smithay::utils::Transform;
use smithay::wayland::compositor::CompositorState;
use smithay::wayland::output::OutputManagerState;
use smithay::wayland::selection::data_device::DataDeviceState;
use smithay::wayland::shell::xdg::XdgShellState;
use smithay::wayland::shm::ShmState;
use smithay::wayland::socket::ListeningSocketSource;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Starts the compositor on its own thread. Returns the socket name (for WAYLAND_DISPLAY) and the
/// command sender.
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
        _seat: seat,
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
