//! text-input-v3: only what tells "a text field has focus" and delivers text.
use super::state::{St, TextInput};
use smithay::reexports::wayland_protocols::wp::text_input::zv3::server::{
    zwp_text_input_manager_v3, zwp_text_input_v3,
};
use smithay::reexports::wayland_server::backend::ClientId;
use smithay::reexports::wayland_server::{
    Client, DataInit, Dispatch, DisplayHandle, GlobalDispatch, New, Resource,
};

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
