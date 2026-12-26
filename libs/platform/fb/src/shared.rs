//! State shared with other threads: queued tasks, the quit flag and the eventfd waking the loop.
use slint::platform::EventLoopProxy;
use slint::PlatformError;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Task = Box<dyn FnOnce() + Send>;

pub(crate) struct Shared {
    pub(crate) wake_fd: i32,
    tasks: Mutex<VecDeque<Task>>,
    pub(crate) quit: AtomicBool,
}

impl Shared {
    pub(crate) fn new() -> Result<Arc<Self>, PlatformError> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(PlatformError::Other("eventfd failed".into()));
        }
        Ok(Arc::new(Self {
            wake_fd: fd,
            tasks: Mutex::new(VecDeque::new()),
            quit: AtomicBool::new(false),
        }))
    }

    fn wake(&self) {
        let one: u64 = 1;
        unsafe { libc::write(self.wake_fd, &one as *const u64 as *const libc::c_void, 8) };
    }

    pub(crate) fn drain_wake(&self) {
        let mut buf: u64 = 0;
        unsafe { libc::read(self.wake_fd, &mut buf as *mut u64 as *mut libc::c_void, 8) };
    }
}

impl Shared {
    /// Run queued tasks one by one; the lock is free while a task runs, so it may queue more.
    pub(crate) fn run_tasks(&self) {
        loop {
            let task = self.tasks.lock().unwrap().pop_front();
            let Some(task) = task else { break };
            task();
        }
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        unsafe { libc::close(self.wake_fd) };
    }
}

pub(crate) struct Proxy(pub(crate) Arc<Shared>);

impl EventLoopProxy for Proxy {
    fn quit_event_loop(&self) -> Result<(), slint::EventLoopError> {
        self.0.quit.store(true, Ordering::SeqCst);
        self.0.wake();
        Ok(())
    }

    fn invoke_from_event_loop(&self, event: Task) -> Result<(), slint::EventLoopError> {
        self.0.tasks.lock().unwrap().push_back(event);
        self.0.wake();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tasks_queued_by_a_task_run_in_the_same_pass() {
        let shared = Shared::new().unwrap();
        let ran = Arc::new(AtomicBool::new(false));
        let (proxy, flag) = (Proxy(shared.clone()), ran.clone());
        Proxy(shared.clone())
            .invoke_from_event_loop(Box::new(move || {
                let inner = Box::new(move || flag.store(true, Ordering::SeqCst));
                proxy.invoke_from_event_loop(inner).unwrap();
            }))
            .unwrap();
        shared.run_tasks();
        assert!(ran.load(Ordering::SeqCst));
    }
}
