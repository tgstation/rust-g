//! Job system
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

#[cfg(feature = "iconforge")]
type ConfigTask = Box<dyn FnOnce() + Send>;

// GAGS holds a cache read lock during a Rayon loop.
// A config write on the same pool can deadlock.
#[cfg(feature = "iconforge")]
#[derive(Default)]
struct ConfigQueue {
    channel: Option<(flume::Sender<ConfigTask>, Receiver<ConfigTask>)>,
    workers: Vec<thread::JoinHandle<()>>,
    outstanding: usize,
}

#[cfg(feature = "iconforge")]
impl ConfigQueue {
    fn submit(&mut self, task: ConfigTask) -> io::Result<()> {
        use std::sync::LazyLock;
        static LIMIT: LazyLock<usize> =
            LazyLock::new(|| thread::available_parallelism().map_or(1, usize::from));

        let (queue, pending) = self.channel.get_or_insert_with(flume::unbounded);
        if self.workers.is_empty() || (self.workers.len() < *LIMIT && !pending.is_empty()) {
            let pending = pending.clone();
            let worker = thread::Builder::new().spawn(move || {
                for task in pending {
                    // On a single CPU, a panic can stop the only worker.
                    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
                }
            });
            match worker {
                Ok(handle) => self.workers.push(handle),
                Err(error) if self.workers.is_empty() => return Err(error),
                Err(_) => {} // Existing workers can still drain the queue.
            }
        }
        queue
            .send(task)
            .map_err(|err| io::Error::other(err.to_string()))?;
        self.outstanding += 1;
        Ok(())
    }

    fn close(&mut self) -> impl Iterator<Item = thread::JoinHandle<()>> {
        self.channel.take();
        self.outstanding = 0;
        self.workers.drain(..)
    }
}

const NO_RESULTS_YET: &str = "NO RESULTS YET";
const NO_SUCH_JOB: &str = "NO SUCH JOB";
const JOB_PANICKED: &str = "JOB PANICKED";

#[derive(Default)]
struct Jobs {
    map: HashMap<JobId, Job>,
    next_job: usize,
    #[cfg(feature = "iconforge")]
    config_queue: ConfigQueue,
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
                self.config_queue.outstanding -= 1;
                if self.config_queue.outstanding == 0 {
                    for handle in self.config_queue.close() {
                        let _ = handle.join();
                    }
                }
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

#[cfg(all(test, feature = "iconforge"))]
mod tests {
    use super::*;
    use std::{
        collections::HashSet,
        sync::{Arc, mpsc},
        time::{Duration, Instant},
    };

    fn result(jobs: &mut Jobs, id: &str) -> Output {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let result = jobs.check(id);
            if result != NO_RESULTS_YET {
                return result;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }

    #[test]
    fn config_jobs_reuse_workers_before_results_are_collected() {
        let mut jobs = Jobs::default();
        let (tx, rx) = mpsc::channel();
        let count = thread::available_parallelism().map_or(1, usize::from) + 1;
        let mut ids = Vec::new();
        for i in 0..count {
            let tx = tx.clone();
            ids.push(
                jobs.start_config(move || {
                    tx.send(thread::current().id()).unwrap();
                    i.to_string()
                })
                .unwrap(),
            );
        }
        let workers: HashSet<_> = (0..count)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert!(
            workers.len() < count,
            "every config started a new OS thread"
        );
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(result(&mut jobs, id), i.to_string());
        }
    }

    #[test]
    fn a_config_panic_does_not_stop_the_queue() {
        let mut jobs = Jobs::default();
        let failed = jobs.start_config(|| panic!("invalid config")).unwrap();
        let next = jobs.start_config(|| "done".to_owned()).unwrap();
        assert_eq!(result(&mut jobs, &failed), JOB_PANICKED);
        assert_eq!(result(&mut jobs, &next), "done");
    }

    #[test]
    fn collecting_the_last_config_releases_its_workers() {
        let mut jobs = Jobs::default();
        let other = jobs.start(|| "unrelated".to_owned());
        let token = Arc::new(());
        let worker = Arc::downgrade(&token);
        let id = jobs
            .start_config(move || {
                thread_local! {
                    static TOKEN: RefCell<Option<Arc<()>>> = const { RefCell::new(None) };
                }
                TOKEN.set(Some(token));
                "done".to_owned()
            })
            .unwrap();
        assert_eq!(result(&mut jobs, &id), "done");
        assert!(
            worker.upgrade().is_none(),
            "an idle config worker survived the batch"
        );
        assert_eq!(result(&mut jobs, &other), "unrelated");
    }
}
