//! Job system
use flume::Receiver;
use std::{cell::RefCell, collections::HashMap, io, thread};

struct Job {
    rx: Receiver<Output>,
    handle: Option<thread::JoinHandle<()>>,
}

type Output = String;
type JobId = String;

const NO_RESULTS_YET: &str = "NO RESULTS YET";
const NO_SUCH_JOB: &str = "NO SUCH JOB";
const JOB_PANICKED: &str = "JOB PANICKED";

#[derive(Default)]
struct Jobs {
    map: HashMap<JobId, Job>,
    next_job: usize,
    background: Vec<thread::JoinHandle<()>>,
    draining: bool,
    panicked: bool,
}

impl Jobs {
    fn spawn(&self, f: impl FnOnce() + Send + 'static) -> io::Result<thread::JoinHandle<()>> {
        if self.draining {
            return Err(io::Error::other("SHUTTING DOWN"));
        }
        thread::Builder::new().spawn(f)
    }

    fn start(&mut self, f: impl FnOnce() -> Output + Send + 'static) -> io::Result<JobId> {
        let (tx, rx) = flume::bounded(1);
        let handle = self.spawn(move || {
            let _ = tx.send(f());
        })?;
        let id = self.next_job.to_string();
        self.next_job += 1;
        self.map.insert(
            id.clone(),
            Job {
                rx,
                handle: Some(handle),
            },
        );
        Ok(id)
    }

    fn check(&mut self, id: &str) -> Output {
        let Some(job) = self.map.get(id) else {
            return NO_SUCH_JOB.to_owned();
        };
        let result = match job.rx.try_recv() {
            Ok(result) => result,
            Err(flume::TryRecvError::Disconnected) => JOB_PANICKED.to_owned(),
            Err(flume::TryRecvError::Empty) => return NO_RESULTS_YET.to_owned(),
        };
        if let Some(handle) = self.map.remove(id).and_then(|job| job.handle) {
            self.panicked |= handle.join().is_err();
        }
        result
    }

    #[cfg(any(feature = "http", feature = "redis_pubsub"))]
    fn reap_background(&mut self) {
        for handle in self
            .background
            .extract_if(.., |handle| handle.is_finished())
        {
            self.panicked |= handle.join().is_err();
        }
    }
}

thread_local! {
    static JOBS: RefCell<Jobs> = RefCell::default();
}

pub fn try_start(f: impl FnOnce() -> Output + Send + 'static) -> crate::error::Result<JobId> {
    Ok(JOBS.with_borrow_mut(|jobs| jobs.start(f))?)
}

pub fn start(f: impl FnOnce() -> Output + Send + 'static) -> JobId {
    try_start(f).unwrap_or_else(|error| error.to_string())
}

#[cfg(any(feature = "http", feature = "redis_pubsub"))]
pub fn start_background(f: impl FnOnce() + Send + 'static) -> io::Result<()> {
    JOBS.with_borrow_mut(|jobs| {
        jobs.reap_background();
        let handle = jobs.spawn(f)?;
        jobs.background.push(handle);
        Ok(())
    })
}

pub fn begin_shutdown() -> Vec<thread::JoinHandle<()>> {
    JOBS.with_borrow_mut(|jobs| {
        jobs.draining = true;
        // DM can still read the results while the workers stop.
        for job in jobs.map.values_mut() {
            if let Some(handle) = job.handle.take() {
                jobs.background.push(handle);
            }
        }
        std::mem::take(&mut jobs.background)
    })
}

pub fn finish_shutdown() -> bool {
    JOBS.with_borrow_mut(|jobs| {
        jobs.draining = false;
        !std::mem::take(&mut jobs.panicked)
    })
}

pub fn check(id: &str) -> String {
    JOBS.with_borrow_mut(|jobs| jobs.check(id))
}
