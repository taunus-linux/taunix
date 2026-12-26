//! [`Layer`]: one layer surface carrying one Slint window, and its Slint window adapter.
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Instant;

use slint::platform::femtovg_renderer::FemtoVGRenderer;
use slint::platform::{WindowAdapter, WindowEvent};
use slint::{PhysicalSize, PlatformError};
use smithay_client_toolkit as sctk;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1;

use crate::gl::GlContext;
use crate::keyboard::KeyEv;
use crate::layer_surface::UnmapSync;
use crate::platform::{shared, Shared};
use crate::spec::{apply_spec, LayerSpec};
use crate::touch::Touch;

thread_local! {
    static TRACE: bool = std::env::var_os("TAUNUS_WL_TRACE").is_some();
}

/// `TAUNUS_WL_TRACE` is set: log frame timing.
pub(crate) fn tracing() -> bool {
    TRACE.with(|t| *t)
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

type TouchFn = Box<dyn FnMut(Touch)>;
type KeyFn = Box<dyn FnMut(&KeyEv) -> bool>;
type ActiveFn = Box<dyn FnMut(bool)>;

/// A layer surface carrying one Slint window.
pub struct Layer {
    pub(crate) window: slint::Window,
    renderer: FemtoVGRenderer,
    layer: ZwlrLayerSurfaceV1,
    wl: WlSurface,
    /// unmaps whose wl_display.sync has not come back: configures sent before the compositor saw
    /// the unmap are stale (it forgot their serials), acking one is a protocol error that kills the
    /// connection
    pub(crate) stale: Cell<u32>,
    spec: RefCell<LayerSpec>,
    size: Cell<(u32, u32)>,
    pub(crate) configured: Cell<bool>,
    pub(crate) visible: Cell<bool>,
    pub(crate) mapped: Cell<bool>,
    pub(crate) needs_redraw: Cell<bool>,
    pub(crate) frame_pending: Cell<Option<Instant>>,
    touch_handler: RefCell<Option<TouchFn>>,
    key_handler: RefCell<Option<KeyFn>>,
    active_handler: RefCell<Option<ActiveFn>>,
}

impl Layer {
    /// A new layer surface with its own GL context and renderer, not yet shown.
    pub(crate) fn create(sh: &Shared, spec: LayerSpec) -> Result<Rc<Layer>, PlatformError> {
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
    /// Only these rectangles (x, y, w, h) take input; `None` = the whole surface, `Some(&[])` =
    /// none.
    pub fn set_input_region(&self, rects: Option<&[(i32, i32, i32, i32)]>) {
        let sh = shared();
        match rects {
            None => self.wl_surface().set_input_region(None),
            Some(rects) => match sctk::compositor::Region::new(&sh.compositor) {
                Ok(region) => {
                    for &(x, y, w, h) in rects {
                        region.add(x, y, w, h);
                    }
                    self.wl_surface().set_input_region(Some(region.wl_region()));
                }
                Err(e) => eprintln!("taunus-wl: input region: {e}"),
            },
        }
        self.wl_surface().commit();
    }
    /// Take raw multi-touch instead of pointer emulation for this window.
    pub fn set_touch_handler(&self, f: impl FnMut(Touch) + 'static) {
        *self.touch_handler.borrow_mut() = Some(Box::new(f));
    }
    /// Keys reach this first while the surface has keyboard focus; `true` = handled (Slint never
    /// sees it).
    pub fn set_key_handler(&self, f: impl FnMut(&KeyEv) -> bool + 'static) {
        *self.key_handler.borrow_mut() = Some(Box::new(f));
    }
    /// Keyboard focus came or went; without a handler the window gets `WindowActiveChanged`.
    pub fn set_active_handler(&self, f: impl FnMut(bool) + 'static) {
        *self.active_handler.borrow_mut() = Some(Box::new(f));
    }
    pub(crate) fn handle_key(&self, ev: &KeyEv) -> bool {
        // taken out while it runs: it may forward to another surface or replace itself
        let Some(mut h) = self.key_handler.borrow_mut().take() else { return false };
        let r = h(ev);
        self.key_handler.borrow_mut().get_or_insert(h);
        r
    }
    pub(crate) fn set_active(&self, on: bool) {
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
    /// It has drawn a frame since it was last shown (the compositor has a picture of it).
    pub fn drawn(&self) -> bool {
        self.mapped.get()
    }
    pub fn size_px(&self) -> (u32, u32) {
        self.size.get()
    }

    pub(crate) fn render(&self) {
        let t = Instant::now();
        if tracing() {
            eprintln!("taunus-wl: render");
        }
        let r = self.renderer.render();
        RENDER_US.fetch_add(t.elapsed().as_micros() as u64, std::sync::atomic::Ordering::Relaxed);
        if let Err(e) = r {
            eprintln!("taunus-wl: render failed: {e}");
        }
        FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        self.mapped.set(true);
        self.frame_pending.set(Some(Instant::now()));
        if self.window.has_active_animations() {
            self.needs_redraw.set(true);
        }
    }

    pub(crate) fn configure(&self, w: u32, h: u32) {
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

    pub(crate) fn dispatch_touch(&self, t: Touch) -> bool {
        if let Some(h) = self.touch_handler.borrow_mut().as_mut() {
            h(t);
            return true;
        }
        false
    }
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
                // remapping after an unmap needs a fresh configure: commit without a buffer, with
                // the layer state set again (labwc only arranges, and so configures, when committed
                // state changed)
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
