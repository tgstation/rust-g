use super::Output;
use flume::{Receiver, Sender};
use std::{
    io,
    sync::{Arc, LazyLock, Weak},
    thread,
};

type ConfigTask = Box<dyn FnOnce() + Send>;

// GAGS holds a cache read lock while it waits for Rayon.
// A config writer on that pool can deadlock.
#[derive(Default)]
pub(super) struct ConfigQueue {
    // Only unfinished tasks keep the channel open, so the workers exit after the last one.
    channel: Weak<(Sender<ConfigTask>, Receiver<ConfigTask>)>,
    workers: Vec<thread::JoinHandle<()>>,
}

impl ConfigQueue {
    pub(super) fn submit(
        &mut self,
        f: impl FnOnce() -> Output + Send + 'static,
    ) -> io::Result<Receiver<Output>> {
        static LIMIT: LazyLock<usize> =
            LazyLock::new(|| thread::available_parallelism().map_or(1, usize::from));

        let channel = self.channel.upgrade().unwrap_or_else(|| {
            // The previous workers no longer take tasks.
            self.finish();
            let channel = Arc::new(flume::unbounded());
            self.channel = Arc::downgrade(&channel);
            channel
        });
        let (queue, pending) = &*channel;
        if self.workers.is_empty() || (self.workers.len() < *LIMIT && !pending.is_empty()) {
            let pending = pending.clone();
            let worker = thread::Builder::new().spawn(move || {
                for task in pending {
                    task();
                }
            });
            match worker {
                Ok(handle) => self.workers.push(handle),
                Err(error) if self.workers.is_empty() => return Err(error),
                Err(_) => {} // Existing workers can still drain the queue.
            }
        }

        let (tx, rx) = flume::bounded(1);
        let open = channel.clone();
        let task: ConfigTask = Box::new(move || {
            // A failed config must not stop the only worker.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
            // Let the last reader join the workers even if the result channel disconnects on panic.
            drop(open);
            if let Ok(output) = result {
                let _ = tx.send(output);
            }
        });
        queue
            .send(task)
            .map_err(|err| io::Error::other(err.to_string()))?;
        Ok(rx)
    }

    // Join the workers if every task has finished.
    pub(super) fn finish(&mut self) {
        if self.channel.strong_count() == 0 {
            for handle in self.workers.drain(..) {
                let _ = handle.join();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::jobs::{self, JOB_PANICKED, NO_RESULTS_YET, Output};
    use std::{
        cell::RefCell,
        collections::HashSet,
        sync::{Arc, Mutex, mpsc},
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

    // The receiver disconnects when the worker thread exits.
    fn start_watched_config(f: fn() -> Output) -> (String, mpsc::Receiver<()>) {
        thread_local! {
            static ALIVE: RefCell<Option<mpsc::Sender<()>>> = const { RefCell::new(None) };
        }
        let (alive, exited) = mpsc::channel();
        let id = jobs::start_config(move || {
            ALIVE.set(Some(alive));
            f()
        });
        (id, exited)
    }

    #[test]
    fn config_jobs_reuse_workers_before_results_are_collected() {
        let (tx, rx) = mpsc::channel();
        let limit = thread::available_parallelism().map_or(1, usize::from);
        let count = limit * 2;
        // Hold the workers until the whole batch is queued.
        let gate = Arc::new(Mutex::new(()));
        let closed = gate.lock().unwrap();
        let mut ids = Vec::new();
        for i in 0..count {
            let (tx, gate) = (tx.clone(), gate.clone());
            ids.push(jobs::start_config(move || {
                tx.send(thread::current().id()).unwrap();
                drop(gate.lock());
                i.to_string()
            }));
        }
        drop(closed);
        let workers: HashSet<_> = (0..count)
            .map(|_| rx.recv_timeout(Duration::from_secs(5)).unwrap())
            .collect();
        assert!(
            workers.len() <= limit,
            "the batch exceeded the worker limit"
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
        let (id, exited) = start_watched_config(|| "done".to_owned());
        assert_eq!(result(&id), "done");
        assert_eq!(
            exited.try_recv(),
            Err(mpsc::TryRecvError::Disconnected),
            "an idle config worker survived the batch"
        );
        assert_eq!(result(&other), "unrelated");
    }

    #[test]
    fn collecting_a_panicked_config_joins_its_worker() {
        let (id, exited) = start_watched_config(|| panic!("invalid config"));
        assert_eq!(result(&id), JOB_PANICKED);
        assert_eq!(exited.try_recv(), Err(mpsc::TryRecvError::Disconnected));
    }

    #[test]
    fn config_workers_exit_with_unread_results() {
        let (id, exited) = start_watched_config(|| "first".to_owned());
        assert_eq!(
            exited.recv_timeout(Duration::from_secs(5)),
            Err(mpsc::RecvTimeoutError::Disconnected),
            "a worker outlived the last config"
        );

        let next = jobs::start_config(|| "next".to_owned());
        assert_eq!(result(&next), "next");
        assert_eq!(jobs::check(&id), "first");
    }
}
