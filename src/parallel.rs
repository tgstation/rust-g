use crate::{byond::catch_panic, error::Result};
use once_cell::sync::OnceCell;
use std::{
    panic::UnwindSafe,
    sync::{PoisonError, RwLock},
    thread::{Builder, JoinHandle},
};

#[derive(Default)]
struct Workers(Vec<JoinHandle<()>>);

impl Workers {
    fn join(&mut self) -> bool {
        let mut ok = true;
        for handle in self.0.drain(..) {
            ok &= handle.join().is_ok();
        }
        ok
    }
}

impl Drop for Workers {
    fn drop(&mut self) {
        // Rayon can start some workers before the pool fails to start.
        self.join();
    }
}

struct Pool {
    // Drop the pool first to signal the threads to stop before Workers joins them.
    rayon: rayon::ThreadPool,
    workers: Workers,
}

impl Pool {
    fn build(threads: usize) -> Result<Self> {
        let mut workers = Workers::default();
        let rayon = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .spawn_handler(|thread| {
                let handle = Builder::new()
                    .name(format!("rust-g-rayon-{}", thread.index()))
                    .spawn(|| thread.run())?;
                workers.0.push(handle);
                Ok(())
            })
            .build()
            .map_err(std::io::Error::other)?;
        Ok(Self { rayon, workers })
    }
}

// The global Rayon pool can outlive the DLL.
static POOL: RwLock<OnceCell<Pool>> = RwLock::new(OnceCell::new());

pub fn run<F, T>(work: F) -> Result<T>
where
    F: FnOnce() -> T + Send + UnwindSafe,
    T: Send,
{
    // A synchronous call from DM must not start another pool during shutdown.
    crate::shutdown::ensure_running()?;
    let guard = POOL.read().unwrap_or_else(PoisonError::into_inner);
    // Zero lets Rayon choose the number of threads.
    let pool = guard.get_or_try_init(|| Pool::build(0))?;
    pool.rayon.install(|| catch_panic(work))
}

/// Runs work that holds a lock during a Rayon loop.
/// A worker that waits in the shared pool can start another job, which could need the same lock.
#[cfg(feature = "iconforge")]
pub fn run_alone<F, T>(work: F) -> Result<T>
where
    F: FnOnce() -> T + Send + UnwindSafe,
    T: Send,
{
    crate::shutdown::ensure_running()?;
    Pool::build(1)?.rayon.install(|| catch_panic(work))
}

pub fn idle() -> bool {
    POOL.try_write().is_ok_and(|pool| pool.get().is_none())
}

pub fn shutdown() -> bool {
    let mut guard = POOL.write().unwrap_or_else(PoisonError::into_inner);
    let Some(Pool { rayon, mut workers }) = guard.take() else {
        return true;
    };
    // Rayon only signals workers to stop. Their thread-local destructors can still use the DLL.
    drop(rayon);
    workers.join()
}
