//! Calls and quit requests from other threads: queued, then the event loop is woken by an eventfd.
use std::ffi::c_void;
use std::sync::{Arc, Mutex};

use slint::platform::EventLoopProxy;

pub(crate) type Calls = Arc<Mutex<Vec<Box<dyn FnOnce() + Send>>>>;

pub(crate) struct LoopProxy {
    pub(crate) calls: Calls,
    pub(crate) wake: i32,
    pub(crate) quit: Arc<std::sync::atomic::AtomicBool>,
}

impl LoopProxy {
    fn poke(&self) {
        let one: u64 = 1;
        unsafe { libc::write(self.wake, &one as *const u64 as *const c_void, 8) };
    }
}

impl EventLoopProxy for LoopProxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
        self.poke();
        Ok(())
    }
    fn invoke_from_event_loop(
        &self,
        event: Box<dyn FnOnce() + Send>,
    ) -> Result<(), slint::EventLoopError> {
        self.calls.lock().unwrap().push(event);
        self.poke();
        Ok(())
    }
}
