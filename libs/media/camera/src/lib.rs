//! The viewfinder for apps: `Viewfinder::start` streams the device's camera (the profile's
//! [camera.capture]) on a thread and hands each picture to the UI thread as a slint::Image, for the
//! theme's `CameraView`:
//!
//! ```ignore
//!     let weak = ui.as_weak();
//!     let cam = taunus_camera::Viewfinder::start(move |state, frame| {
//!         if let Some(ui) = weak.upgrade() {
//!             ui.set_camera_state(taunus_camera::view_state!(CameraState, state));
//!             if let Some(f) = frame { ui.set_camera_frame(f); }
//!         }
//!     });
//! ```
//!
//! The camera runs only while the Viewfinder lives: drop it as soon as the picture is not on screen
//! (the privacy indicator shows the camera in use). A closed cover or the camera switch stop the
//! sensor until they open again.
pub mod exposure;
pub mod isp;
pub mod pipeline;
mod switches;
pub mod v4l2;
mod viewfinder;
mod worker;

pub use viewfinder::{State, Viewfinder};
