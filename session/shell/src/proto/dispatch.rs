//! What the compositor says on the protocol connection.
use super::input::Field;
use super::{Event, Ext, Pending, St};
use wayland_client::globals::GlobalListContents;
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
    event_created_child!(St, ZwlrForeignToplevelManagerV1, [
        wlrm::EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ())
    ]);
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
    event_created_child!(St, ExtForeignToplevelListV1, [
        extl::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, ())
    ]);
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
