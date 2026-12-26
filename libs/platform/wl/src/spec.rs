//! Where a layer surface goes: [`LayerSpec`] and [`with_layer`], which hands one to the next
//! window.
use std::cell::RefCell;

use sctk::shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer as LayerKind};
use smithay_client_toolkit as sctk;
use wayland_client::Proxy;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, ZwlrLayerSurfaceV1,
};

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

thread_local! {
    static NEXT_SPEC: RefCell<Option<LayerSpec>> = const { RefCell::new(None) };
}

/// Create Slint windows inside `f` as layer surfaces placed by `spec`.
pub fn with_layer<R>(spec: LayerSpec, f: impl FnOnce() -> R) -> R {
    NEXT_SPEC.with(|n| *n.borrow_mut() = Some(spec));
    let r = f();
    NEXT_SPEC.with(|n| n.borrow_mut().take());
    r
}

/// The spec [`with_layer`] set for the window being created.
pub(crate) fn next_spec() -> LayerSpec {
    NEXT_SPEC.with(|n| n.borrow().clone()).unwrap_or_default()
}

pub(crate) fn apply_spec(layer: &ZwlrLayerSurfaceV1, s: &LayerSpec) {
    if layer.version() >= 2 {
        layer.set_layer(s.layer.into());
    }
    layer.set_anchor(zwlr_layer_surface_v1::Anchor::from_bits_truncate(s.anchor.bits()));
    layer.set_size(s.size.0, s.size.1);
    layer.set_exclusive_zone(s.exclusive);
    layer.set_keyboard_interactivity(s.keyboard.into());
    layer.set_margin(s.margin.0, s.margin.1, s.margin.2, s.margin.3);
}
