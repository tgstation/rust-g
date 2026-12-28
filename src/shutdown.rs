use std::{
    cell::RefCell,
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

thread_local! {
    static SHUTDOWN: RefCell<Option<Shutdown>> = const { RefCell::new(None) };
}

#[cfg(any(feature = "jobs", feature = "rayon"))]
pub fn ensure_running() -> std::io::Result<()> {
    if SHUTDOWN.with_borrow(Option::is_some) {
        return Err(std::io::Error::other("SHUTTING DOWN"));
    }
    Ok(())
}

struct Shutdown {
    started: Instant,
    state: State,
}

enum State {
    Ready(Vec<JoinHandle<()>>),
    Joining(JoinHandle<bool>),
    Failed,
}

impl Shutdown {
    fn begin() -> Self {
        let started = Instant::now();
        #[cfg(feature = "redis_pubsub")]
        crate::redis_pubsub::disconnect();

        #[cfg(feature = "jobs")]
        let workers = crate::jobs::begin_shutdown();
        #[cfg(not(feature = "jobs"))]
        let workers = Vec::new();
        Self {
            started,
            state: State::Ready(workers),
        }
    }

    fn check(&mut self) -> Option<bool> {
        if let State::Ready(workers) = &mut self.state {
            #[cfg(feature = "rayon")]
            let idle = crate::parallel::idle();
            #[cfg(not(feature = "rayon"))]
            let idle = true;
            if workers.is_empty() && idle {
                return Some(true);
            }

            // Keep the handles for another attempt if the OS cannot start a thread.
            let (tx, rx) = mpsc::channel::<Vec<JoinHandle<()>>>();
            let joiner = thread::Builder::new()
                .spawn(move || {
                    let mut ok = true;
                    for handle in rx.recv().expect("missing workers") {
                        ok &= handle.join().is_ok();
                    }
                    // An accepted IconForge job can still need Rayon after shutdown starts.
                    #[cfg(feature = "rayon")]
                    let ok = crate::parallel::shutdown() && ok;
                    ok
                })
                .ok()?;
            let workers = std::mem::take(workers);
            self.state = State::Joining(joiner);
            tx.send(workers).ok()?;
        }

        // If the joiner panics, we cannot prove that the DLL is safe to unload.
        if let State::Joining(joiner) = std::mem::replace(&mut self.state, State::Failed) {
            if joiner.is_finished() {
                return joiner.join().ok();
            }
            self.state = State::Joining(joiner);
        }
        None
    }
}

pub fn poll(timeout_seconds: &str) -> &'static str {
    SHUTDOWN.with_borrow_mut(|current| {
        let shutdown = current.get_or_insert_with(Shutdown::begin);
        if let Some(ok) = shutdown.check() {
            // The library can stay loaded across a reboot, so the next round must be able to start jobs.
            *current = None;
            #[cfg(feature = "jobs")]
            let ok = crate::jobs::finish_shutdown() && ok;
            return if ok { "Ok" } else { "Worker panicked" };
        }
        if !timeout_seconds.is_empty() {
            let timeout = timeout_seconds
                .parse::<f64>()
                .ok()
                .and_then(|s| Duration::try_from_secs_f64(s).ok())
                .unwrap_or_default();
            if shutdown.started.elapsed() >= timeout {
                return "Timed out";
            }
        }
        "Pending"
    })
}

#[cfg(all(test, feature = "jobs"))]
pub fn wait_for_shutdown() -> &'static str {
    loop {
        let status = poll("5");
        if status != "Pending" {
            return status;
        }
        thread::yield_now();
    }
}

#[cfg(all(test, feature = "jobs"))]
#[test]
fn timeout_keeps_workers_tracked_until_thread_local_cleanup_finishes() {
    struct Cleanup(mpsc::Sender<()>, mpsc::Receiver<()>);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = self.0.send(());
            let _ = self.1.recv_timeout(Duration::from_secs(5));
        }
    }
    thread_local! {
        static CLEANUP: RefCell<Option<Cleanup>> = const { RefCell::new(None) };
    }
    let (started, wait) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let id = crate::jobs::start(move || {
        CLEANUP.set(Some(Cleanup(started, resume)));
        "done".to_owned()
    });
    wait.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(poll("0"), "Timed out");
    assert_eq!(poll(""), "Pending");
    assert_eq!(crate::jobs::check(&id), "done");
    assert_eq!(crate::jobs::start(String::new), "SHUTTING DOWN");
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let status = poll("0");
        if status == "Ok" {
            break;
        }
        assert_eq!(status, "Timed out");
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    let next = crate::jobs::try_start(|| "new".to_owned()).unwrap();
    assert_eq!(wait_for_shutdown(), "Ok");
    assert_eq!(crate::jobs::check(&next), "new");
    assert_eq!(wait_for_shutdown(), "Ok");
}
