//! Keeps a call quick on a busy Mac: the threads that hear and speak go before ordinary work, and the app does not nap
//! while you talk. macOS starts every thread at ordinary priority, whoever starts it, so each one is raised by itself.
//! On other systems all of this does nothing.
//!
//! The priority is set as a number, since asking for a quality-of-service class can leave a thread where it was: on a
//! Mac compiling flat out, 400 ms of work took 1,600 ms with the class and 400 ms with the number.

#[cfg(target_os = "macos")]
use objc2::{
    rc::Retained,
    runtime::{NSObjectProtocol, ProtocolObject},
};

/// Puts the thread that calls it before ordinary work.
pub fn raise() {
    #[cfg(target_os = "macos")]
    mac::raise(mac::this_thread());
}

/// Runs `start`, and puts the threads it started before ordinary work: for a library that starts its own.
pub fn raise_started<T>(start: impl FnOnce() -> T) -> T {
    #[cfg(target_os = "macos")]
    let before = mac::Threads::now();
    let started = start();
    #[cfg(target_os = "macos")]
    mac::Threads::now().raise_new(&before);
    started
}

/// Keeps the app from napping for as long as it is held.
pub struct Awake {
    #[cfg(target_os = "macos")]
    activity: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

// SAFETY: the activity is only a token to hand back, and `NSProcessInfo` takes it on any thread.
#[cfg(target_os = "macos")]
unsafe impl Send for Awake {}

impl Awake {
    pub fn new() -> Awake {
        #[cfg(target_os = "macos")]
        {
            use objc2_foundation::{ns_string, NSActivityOptions, NSProcessInfo};
            Awake { activity: NSProcessInfo::processInfo().beginActivityWithOptions_reason(NSActivityOptions::UserInteractive, ns_string!("On a call")) }
        }
        #[cfg(not(target_os = "macos"))]
        Awake {}
    }
}

#[cfg(target_os = "macos")]
impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: the token came from `beginActivityWithOptions_reason`, and is handed back once.
        unsafe { objc2_foundation::NSProcessInfo::processInfo().endActivity(&self.activity) }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use libc::{c_int, kern_return_t, mach_port_t, pthread_t};

    /// Where macOS runs what a person is waiting for this moment. Ordinary work runs at 31.
    pub(super) const WAITED_FOR: c_int = 47;

    // `libc` leaves these to others.
    extern "C" {
        static mach_task_self_: mach_port_t;
        fn mach_port_deallocate(task: mach_port_t, port: mach_port_t) -> kern_return_t;
    }

    pub(super) fn this_thread() -> pthread_t {
        // SAFETY: it only names the thread that calls it.
        unsafe { libc::pthread_self() }
    }

    pub(super) fn raise(thread: pthread_t) {
        // SAFETY: the thread is alive, and zero is a fair start for a plain struct of numbers.
        unsafe {
            let mut wanted: libc::sched_param = std::mem::zeroed();
            wanted.sched_priority = WAITED_FOR;
            libc::pthread_setschedparam(thread, libc::SCHED_OTHER, &wanted);
        }
    }

    /// Every thread of the app at one moment.
    pub(super) struct Threads(Vec<mach_port_t>);

    impl Threads {
        pub(super) fn now() -> Threads {
            let (mut list, mut count) = (std::ptr::null_mut(), 0);
            // SAFETY: the kernel gives a list of `count` threads, which is copied and handed back.
            unsafe {
                if libc::task_threads(mach_task_self_, &mut list, &mut count) != libc::KERN_SUCCESS {
                    return Threads(vec![]);
                }
                let threads = std::slice::from_raw_parts(list, count as usize).to_vec();
                libc::vm_deallocate(mach_task_self_, list as usize, count as usize * size_of::<mach_port_t>());
                Threads(threads)
            }
        }

        /// Raises each of these that is not in `before`.
        pub(super) fn raise_new(&self, before: &Threads) {
            for port in self.0.iter().copied().filter(|port| !before.0.contains(port)) {
                // SAFETY: a port that is no longer a thread's gives none.
                let thread = unsafe { libc::pthread_from_mach_thread_np(port) };
                if thread != 0 {
                    raise(thread);
                }
            }
        }
    }

    impl Drop for Threads {
        fn drop(&mut self) {
            for port in &self.0 {
                // SAFETY: each came from `task_threads`, which left it to us to hand back.
                unsafe { mach_port_deallocate(mach_task_self_, *port) };
            }
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use std::{os::unix::thread::JoinHandleExt, sync::mpsc};

    /// What macOS itself says the thread runs at.
    fn priority(thread: libc::pthread_t) -> i32 {
        // SAFETY: the thread is alive, and the kernel fills in as much as `count` says there is room for.
        unsafe {
            let mut info: libc::thread_extended_info = std::mem::zeroed();
            let mut count = libc::THREAD_EXTENDED_INFO_COUNT;
            let port = libc::pthread_mach_thread_np(thread);
            let asked = libc::thread_info(port, libc::THREAD_EXTENDED_INFO as _, (&raw mut info).cast(), &mut count);
            assert_eq!(asked, libc::KERN_SUCCESS);
            info.pth_priority
        }
    }

    /// What a raised thread runs at: a `nice` run of the tests lowers every thread by as much as it was told.
    fn waited_for() -> i32 {
        // SAFETY: it only reads how nice this process is.
        mac::WAITED_FOR - unsafe { libc::getpriority(libc::PRIO_PROCESS, 0) }
    }

    /// Whether macOS holds this whole process below ordinary work, as it does a job on GitHub's Macs: none of its
    /// threads can rise then.
    fn held_down() -> bool {
        std::thread::spawn(|| priority(mac::this_thread())).join().unwrap() < 31
    }

    #[test]
    fn a_thread_starts_ordinary_and_is_raised_by_itself() {
        if held_down() {
            return;
        }
        let now = || priority(mac::this_thread());
        let (ordinary, raised) = std::thread::spawn(move || {
            let ordinary = now();
            raise();
            (ordinary, now())
        })
        .join()
        .unwrap();
        assert!(ordinary < raised, "{ordinary}, then {raised}");
        assert_eq!(raised, waited_for());
    }

    #[test]
    fn a_thread_someone_else_started_is_raised() {
        if held_down() {
            return;
        }
        let (end, wait) = mpsc::channel::<()>();
        let theirs = raise_started(|| std::thread::spawn(move || wait.recv()));
        assert_eq!(priority(theirs.as_pthread_t()), waited_for());
        end.send(()).unwrap();
        theirs.join().unwrap().unwrap();
    }

    #[test]
    fn the_app_is_kept_awake_and_let_go() {
        drop(Awake::new());
    }
}
