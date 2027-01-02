use crate::byond::GameThreadOnly;
use chrono::{FixedOffset, Local};

const RECHECK_AFTER_SECS: u64 = 60;

static LOCAL_OFFSET: GameThreadOnly<Option<(FixedOffset, i64)>> = GameThreadOnly::new(None);

/// The server's current UTC offset, albeit up to a minute out of date.
///
/// Use this instead of `chrono::Local`, which re-checks `/etc/localtime` every second on Linux,
/// and asks Windows for the time zone on every single call.
///
/// Takes `now_secs` from an already-fetched `Utc::now().timestamp()` so callers do not pay for
/// an extra `Instant::now()` clock read on every call.
///
/// # Safety
/// Must only be called from BYOND's main thread.
#[inline]
pub unsafe fn local_offset(now_secs: i64) -> FixedOffset {
    // SAFETY: the caller pinky promises we're on the only thread that touches this.
    let cache = unsafe { LOCAL_OFFSET.get_mut() };
    if let Some((offset, checked_at)) = *cache
        && now_secs.abs_diff(checked_at) < RECHECK_AFTER_SECS
    {
        return offset;
    }
    refresh_local_offset(cache, now_secs)
}

#[cold]
#[inline(never)]
fn refresh_local_offset(cache: &mut Option<(FixedOffset, i64)>, now_secs: i64) -> FixedOffset {
    let offset = *Local::now().offset();
    *cache = Some((offset, now_secs));
    offset
}
