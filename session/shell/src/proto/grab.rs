//! The input method's keyboard grab (TV on-screen keyboard): while the keyboard is up, every
//! hardware key comes here instead of to the app. Keys the keyboard does not use are typed on
//! through a second virtual keyboard that carries the grab's own keymap, so a hardware keyboard's
//! layout is kept. Child module of proto.rs.
use super::*;
use wayland_client::protocol::wl_keyboard::KeyState;
use wayland_client::{Dispatch, WEnum};
use wayland_protocols_misc::zwp_input_method_v2::client::zwp_input_method_keyboard_grab_v2::{
    self as grab, ZwpInputMethodKeyboardGrabV2,
};

/// What the grab needs from the dispatch thread's state.
#[derive(Default)]
pub(super) struct GrabSt {
    pub vkm: Option<ZwpVirtualKeyboardManagerV1>,
    pub seat: Option<WlSeat>,
}

/// Shared between the UI thread (grab, release, replay) and the dispatch thread (keymap).
#[derive(Default)]
pub(super) struct Grab {
    pub im: Option<ZwpInputMethodV2>,
    pub qh: Option<QueueHandle<St>>,
    pub grab: Mutex<Option<ZwpInputMethodKeyboardGrabV2>>,
    /// the passthrough keyboard, with the grabbed keyboard's keymap
    pub pass: Arc<Mutex<Option<ZwpVirtualKeyboardV1>>>,
}

impl Proto {
    /// Take (true) or give back (false) the hardware keys.
    pub fn grab_keys(&self, on: bool) {
        let mut g = self.grab.grab.lock().unwrap();
        match (on, g.is_some()) {
            (true, false) => {
                if let (Some(im), Some(qh)) = (&self.grab.im, &self.grab.qh) {
                    *g = Some(im.grab_keyboard(qh, ()));
                }
            }
            (false, true) => {
                if let Some(k) = g.take() {
                    k.release();
                }
            }
            _ => return,
        }
        drop(g);
        self.flush();
    }

    pub fn keys_grabbed(&self) -> bool {
        self.grab.grab.lock().unwrap().is_some()
    }

    /// Type a grabbed key on, as the hardware keyboard would have.
    pub fn pass_key(&self, code: u32, pressed: bool) {
        if let Some(vk) = self.grab.pass.lock().unwrap().as_ref() {
            vk.key(now_ms(), code, pressed as u32);
        }
        self.flush();
    }
}

impl Dispatch<ZwpInputMethodKeyboardGrabV2, ()> for St {
    fn event(
        st: &mut Self,
        _: &ZwpInputMethodKeyboardGrabV2,
        ev: grab::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match ev {
            grab::Event::Keymap { format, fd, size } => {
                let (Some(vkm), Some(seat)) = (&st.grab.vkm, &st.grab.seat) else { return };
                let vk = vkm.create_virtual_keyboard(seat, qh, ());
                vk.keymap(u32::from(format), fd.as_fd(), size);
                if let Some(old) = st.pass.lock().unwrap().replace(vk) {
                    old.destroy();
                }
            }
            grab::Event::Key { key, state, .. } => {
                let pressed = matches!(state, WEnum::Value(KeyState::Pressed));
                (st.sink)(Event::GrabKey { code: key, pressed });
            }
            grab::Event::Modifiers { mods_depressed, mods_latched, mods_locked, group, .. } => {
                // the passthrough keyboard keeps the hardware's modifiers (Shift held while typing
                // on)
                if let Some(vk) = st.pass.lock().unwrap().as_ref() {
                    vk.modifiers(mods_depressed, mods_latched, mods_locked, group);
                }
            }
            _ => {}
        }
    }
}
