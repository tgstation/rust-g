use std::{io, thread};

type ConfigTask = Box<dyn FnOnce() + Send>;

// GAGS holds a cache read lock while it waits for Rayon.
// A config writer on that pool can deadlock.
#[derive(Default)]
pub(super) struct ConfigQueue {
    channel: Option<(flume::Sender<ConfigTask>, flume::Receiver<ConfigTask>)>,
    workers: Vec<thread::JoinHandle<()>>,
    outstanding: usize,
}

impl ConfigQueue {
    pub(super) fn submit(&mut self, task: ConfigTask) -> io::Result<()> {
        use std::sync::LazyLock;
        static LIMIT: LazyLock<usize> =
            LazyLock::new(|| thread::available_parallelism().map_or(1, usize::from));

        let (queue, pending) = self.channel.get_or_insert_with(flume::unbounded);
        if self.workers.is_empty() || (self.workers.len() < *LIMIT && !pending.is_empty()) {
            let pending = pending.clone();
            let worker = thread::Builder::new().spawn(move || {
                for task in pending {
                    // A failed task must not stop the only worker.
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

    pub(super) fn finish(&mut self) -> bool {
        self.outstanding -= 1;
        if self.outstanding != 0 {
            return true;
        }
        let mut ok = true;
        for handle in self.close() {
            ok &= handle.join().is_ok();
        }
        ok
    }

    pub(super) fn close(&mut self) -> impl Iterator<Item = thread::JoinHandle<()>> {
        self.channel.take();
        self.outstanding = 0;
        self.workers.drain(..)
    }
}

#[cfg(test)]
mod tests {
    use crate::jobs::{self, JOB_PANICKED, NO_RESULTS_YET, Output};
    use std::{
        cell::RefCell,
        collections::HashSet,
        sync::{Arc, mpsc},
        thread,
        time::{Duration, Instant},
    };

    fn result(id: &str) -> Output {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let result = jobs::check(id);
            if result != NO_RESULTS_YET {
                return result;
            }
            assert!(Instant::now() < deadline);
            thread::yield_now();
        }
    }

    #[test]
    fn config_jobs_reuse_workers_before_results_are_collected() {
        let (tx, rx) = mpsc::channel();
        let count = thread::available_parallelism().map_or(1, usize::from) + 1;
        let mut ids = Vec::new();
        for i in 0..count {
            let tx = tx.clone();
            ids.push(jobs::start_config(move || {
                tx.send(thread::current().id()).unwrap();
                i.to_string()
            }));
        }
        let workers: HashSet<_> = (0..count)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert!(
            workers.len() < count,
            "every config started a new OS thread"
        );
        for (i, id) in ids.iter().enumerate() {
            assert_eq!(result(id), i.to_string());
        }
    }

    #[test]
    fn a_config_panic_does_not_stop_the_queue() {
        let failed = jobs::start_config(|| panic!("invalid config"));
        let next = jobs::start_config(|| "done".to_owned());
        assert_eq!(result(&failed), JOB_PANICKED);
        assert_eq!(result(&next), "done");
    }

    #[test]
    fn collecting_the_last_config_releases_its_workers() {
        let other = jobs::start(|| "unrelated".to_owned());
        let token = Arc::new(());
        let worker = Arc::downgrade(&token);
        let id = jobs::start_config(move || {
            thread_local! {
                static TOKEN: RefCell<Option<Arc<()>>> = const { RefCell::new(None) };
            }
            TOKEN.set(Some(token));
            "done".to_owned()
        });
        assert_eq!(result(&id), "done");
        assert!(
            worker.upgrade().is_none(),
            "an idle config worker survived the batch"
        );
        assert_eq!(result(&other), "unrelated");
    }
}
