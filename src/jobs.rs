//! Job system
use crate::byond::GameThreadOnly;
use flume::Receiver;
use std::{borrow::Cow, collections::BTreeMap, thread};

struct Job {
    rx: Receiver<Output>,
    handle: thread::JoinHandle<()>,
}

type Output = String;
type JobId = String;

const NO_RESULTS_YET: &[u8] = b"NO RESULTS YET";
const NO_SUCH_JOB: &[u8] = b"NO SUCH JOB";
const JOB_PANICKED: &[u8] = b"JOB PANICKED";

struct Jobs {
    map: BTreeMap<usize, Job>,
    next_job: usize,
}

impl Jobs {
    fn start<F: FnOnce() -> Output + Send + 'static>(&mut self, f: F) -> JobId {
        let (tx, rx) = flume::bounded(1);
        let handle = thread::spawn(move || {
            let _ = tx.send(f());
        });
        let id = self.next_job;
        self.next_job += 1;
        self.map.insert(id, Job { rx, handle });
        id.to_string()
    }

    fn check(&mut self, id: &str) -> Cow<'static, [u8]> {
        let Ok(id) = id.parse::<usize>() else {
            return Cow::Borrowed(NO_SUCH_JOB);
        };
        let Some(job) = self.map.get(&id) else {
            return Cow::Borrowed(NO_SUCH_JOB);
        };
        let result = match job.rx.try_recv() {
            Ok(result) => Cow::Owned(result.into_bytes()),
            Err(flume::TryRecvError::Disconnected) => Cow::Borrowed(JOB_PANICKED),
            Err(flume::TryRecvError::Empty) => return Cow::Borrowed(NO_RESULTS_YET),
        };
        if let Some(job) = self.map.remove(&id) {
            let _ = job.handle.join();
        }
        result
    }
}

// The worker threads never touch this, they just send their result through the channel.
static JOBS: GameThreadOnly<Jobs> = GameThreadOnly::new(Jobs {
    map: BTreeMap::new(),
    next_job: 0,
});

/// Only call this from a `byond_fn!`, never from inside another job.
pub fn start<F: FnOnce() -> Output + Send + 'static>(f: F) -> JobId {
    // SAFETY: only `byond_fn!`s call this, and `f` runs on the new thread, without the reference.
    unsafe { JOBS.get_mut() }.start(f)
}

/// Only call this from a `byond_fn!`, never from inside a job.
pub fn check(id: &str) -> Cow<'static, [u8]> {
    // SAFETY: only `byond_fn!`s call this, and nothing in `check` calls back into us.
    unsafe { JOBS.get_mut() }.check(id)
}
