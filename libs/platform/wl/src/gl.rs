//! EGL (libEGL loaded at runtime) and one GLES context per surface, as Slint's renderer wants it.
use std::error::Error;
use std::ffi::{c_void, CStr};
use std::num::NonZeroU32;
use std::rc::Rc;

use khronos_egl as egl;
use slint::platform::femtovg_renderer::OpenGLInterface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Proxy, QueueHandle};

use crate::state::State;

type Egl = egl::DynamicInstance<egl::EGL1_4>;
type BoxErr = Box<dyn Error + Send + Sync>;

pub(crate) struct EglShared {
    egl: Egl,
    display: egl::Display,
    config: egl::Config,
    gles3: bool,
}

impl EglShared {
    pub(crate) fn new(conn: &Connection) -> Result<Self, Box<dyn Error>> {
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

pub(crate) struct GlContext {
    egl: Rc<EglShared>,
    surface: egl::Surface,
    context: egl::Context,
    wl_egl: wayland_egl::WlEglSurface,
    wl: WlSurface,
    qh: QueueHandle<State>,
}

impl GlContext {
    pub(crate) fn new(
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
        // Interval 0: we pace with our own frame callbacks. With 1, every swap leaves a Mesa
        // throttle callback that the next swap waits for, whatever the interval is by then; a
        // covered (home under an app) or unmapped surface never gets it, and the whole shell hangs
        // in eglSwapBuffers (then labwc drops us).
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
