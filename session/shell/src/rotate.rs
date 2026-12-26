//! The display's rotation from the device profile (display.output, display.rotation), applied through
//! wlr-output-management before the shell makes its surfaces, so they start at the size the user sees.
use wayland_client::protocol::{wl_output::Transform, wl_registry};
use wayland_client::{event_created_child, Connection, Dispatch, Proxy, QueueHandle, WEnum};
use wayland_protocols_wlr::output_management::v1::client::{
    zwlr_output_configuration_head_v1::ZwlrOutputConfigurationHeadV1 as ConfHead,
    zwlr_output_configuration_v1::{self as conf, ZwlrOutputConfigurationV1 as Conf},
    zwlr_output_head_v1::{self as head, ZwlrOutputHeadV1 as Head},
    zwlr_output_manager_v1::{self as manager, ZwlrOutputManagerV1 as Manager},
    zwlr_output_mode_v1::ZwlrOutputModeV1 as Mode,
};

struct HeadInfo {
    head: Head,
    name: String,
    enabled: bool,
    transform: Option<Transform>,
}

#[derive(Default)]
struct St {
    manager: Option<Manager>,
    heads: Vec<HeadInfo>,
    serial: Option<u32>,
    /// None: waiting; Some(true) applied
    result: Option<bool>,
}

fn transform(deg: u16) -> Transform {
    match deg {
        90 => Transform::_90,
        180 => Transform::_180,
        270 => Transform::_270,
        _ => Transform::Normal,
    }
}

/// Turn the profile's output (no-op when it already is, or when the compositor cannot).
pub fn apply() {
    let p = match taunus_device::get() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("taunus-shell: {e}");
            return;
        }
    };
    if let Err(e) = run(&p.display.output, transform(p.display.rotation)) {
        eprintln!("taunus-shell: rotation: {e}");
    }
}

fn run(output: &str, want: Transform) -> Result<(), String> {
    let conn = Connection::connect_to_env().map_err(|e| e.to_string())?;
    let mut q = conn.new_event_queue();
    let qh = q.handle();
    let _reg = conn.display().get_registry(&qh, ());
    let mut st = St::default();
    q.roundtrip(&mut st).map_err(|e| e.to_string())?;
    if st.manager.is_none() {
        return Err("no zwlr_output_manager_v1".into());
    }
    // the heads and their state, up to the manager's `done`
    while st.serial.is_none() {
        q.blocking_dispatch(&mut st).map_err(|e| e.to_string())?;
    }
    let Some(h) = st.heads.iter().find(|h| h.name == output) else {
        return Err(format!("no output {output}"));
    };
    if h.transform == Some(want) {
        return Ok(());
    }
    let c = st.manager.as_ref().unwrap().create_configuration(st.serial.unwrap(), &qh, ());
    for h in &st.heads {
        if !h.enabled {
            c.disable_head(&h.head);
            continue;
        }
        let ch = c.enable_head(&h.head, &qh, ());
        if h.name == output {
            ch.set_transform(want);
        }
    }
    c.apply();
    while st.result.is_none() {
        q.blocking_dispatch(&mut st).map_err(|e| e.to_string())?;
    }
    c.destroy();
    if st.result == Some(true) {
        eprintln!("taunus-shell: {output} turned to {want:?}");
        Ok(())
    } else {
        Err("the compositor did not apply it".into())
    }
}

impl Dispatch<wl_registry::WlRegistry, ()> for St {
    fn event(
        st: &mut Self,
        r: &wl_registry::WlRegistry,
        e: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global { name, interface, version } = e {
            if interface == Manager::interface().name {
                st.manager = Some(r.bind(name, version.min(4), qh, ()));
            }
        }
    }
}

impl Dispatch<Manager, ()> for St {
    fn event(
        st: &mut Self,
        _: &Manager,
        e: manager::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match e {
            manager::Event::Head { head } => st.heads.push(HeadInfo {
                head,
                name: String::new(),
                enabled: false,
                transform: None,
            }),
            manager::Event::Done { serial } => st.serial = Some(serial),
            _ => {}
        }
    }

    event_created_child!(St, Manager, [manager::EVT_HEAD_OPCODE => (Head, ())]);
}

impl Dispatch<Head, ()> for St {
    fn event(
        st: &mut Self,
        h: &Head,
        e: head::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(i) = st.heads.iter_mut().find(|x| x.head == *h) else { return };
        match e {
            head::Event::Name { name } => i.name = name,
            head::Event::Enabled { enabled } => i.enabled = enabled != 0,
            head::Event::Transform { transform: WEnum::Value(t) } => i.transform = Some(t),
            head::Event::Finished => st.heads.retain(|x| x.head != *h),
            _ => {}
        }
    }

    event_created_child!(St, Head, [head::EVT_MODE_OPCODE => (Mode, ())]);
}

impl Dispatch<Mode, ()> for St {
    fn event(
        _: &mut Self,
        _: &Mode,
        _: wayland_protocols_wlr::output_management::v1::client::zwlr_output_mode_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<Conf, ()> for St {
    fn event(
        st: &mut Self,
        _: &Conf,
        e: conf::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        st.result = match e {
            conf::Event::Succeeded => Some(true),
            conf::Event::Failed | conf::Event::Cancelled => Some(false),
            _ => return,
        };
    }
}

impl Dispatch<ConfHead, ()> for St {
    fn event(
        _: &mut Self,
        _: &ConfHead,
        _: wayland_protocols_wlr::output_management::v1::client::zwlr_output_configuration_head_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
