//! Job system
#[cfg(feature = "iconforge")]
mod config;

use flume::Receiver;
#[cfg(feature = "iconforge")]
use std::io;
use std::{cell::RefCell, collections::HashMap, thread};

struct Job {
    rx: Receiver<Output>,
    worker: Worker,
}

enum Worker {
    Thread(thread::JoinHandle<()>),
    #[cfg(feature = "iconforge")]
    Config,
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
    #[cfg(feature = "iconforge")]
    config_queue: config::ConfigQueue,
}

impl Jobs {
    fn start(&mut self, f: impl FnOnce() -> Output + Send + 'static) -> JobId {
        let (tx, rx) = flume::bounded(1);
        let handle = thread::spawn(move || {
            let _ = tx.send(f());
        });
        self.register(rx, Worker::Thread(handle))
    }

    fn register(&mut self, rx: Receiver<Output>, worker: Worker) -> JobId {
        let id = self.next_job.to_string();
        self.next_job += 1;
        self.map.insert(id.clone(), Job { rx, worker });
        id
    }

    // Greyscale submits all configs before it reads the results.
    // One thread per config can exhaust the address space of a 32-bit process.
    #[cfg(feature = "iconforge")]
    fn start_config(&mut self, f: impl FnOnce() -> Output + Send + 'static) -> io::Result<JobId> {
        let (tx, rx) = flume::bounded(1);
        self.config_queue.submit(Box::new(move || {
            let _ = tx.send(f());
        }))?;
        Ok(self.register(rx, Worker::Config))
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
        match self.map.remove(id).map(|job| job.worker) {
            Some(Worker::Thread(handle)) => {
                let _ = handle.join();
            }
            #[cfg(feature = "iconforge")]
            Some(Worker::Config) => {
                self.config_queue.finish();
            }
            None => {}
        }
        result
    }
}

thread_local! {
    static JOBS: RefCell<Jobs> = RefCell::default();
}

#[cfg(feature = "iconforge")]
pub fn start_config(f: impl FnOnce() -> Output + Send + 'static) -> JobId {
    JOBS.with_borrow_mut(|jobs| jobs.start_config(f))
        .unwrap_or_else(|error| error.to_string())
}

pub fn start(f: impl FnOnce() -> Output + Send + 'static) -> JobId {
    JOBS.with_borrow_mut(|jobs| jobs.start(f))
}

pub fn check(id: &str) -> String {
    JOBS.with_borrow_mut(|jobs| jobs.check(id))
}
