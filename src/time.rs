use crate::{byond::GameThreadOnly, local_offset::local_offset};
use chrono::{DateTime, FixedOffset, TimeDelta, Utc};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

static INSTANTS: GameThreadOnly<BTreeMap<String, Instant>> = GameThreadOnly::new(BTreeMap::new());

fn get_or_start_elapsed(instant_id: &str) -> Duration {
    // SAFETY: BYOND only calls us from one thread.
    let map = unsafe { INSTANTS.get_mut() };
    match map.get(instant_id) {
        Some(instant) => instant.elapsed(),
        None => {
            map.insert(instant_id.to_owned(), Instant::now());
            Duration::ZERO
        }
    }
}

byond_fn!(fn time_microseconds(instant_id) {
    Some(get_or_start_elapsed(instant_id).as_micros().to_string())
});

byond_fn!(fn time_milliseconds(instant_id) {
    Some(get_or_start_elapsed(instant_id).as_millis().to_string())
});

byond_fn!(fn time_reset(instant_id) {
    // SAFETY: BYOND only calls us from one thread.
    let map = unsafe { INSTANTS.get_mut() };
    match map.get_mut(instant_id) {
        Some(instant) => *instant = Instant::now(),
        None => {
            map.insert(instant_id.to_owned(), Instant::now());
        }
    }
    Some("")
});

byond_fn!(
    fn unix_timestamp() {
        let duration = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap();
        // u32 avoids 64-bit division helpers on 32-bit i686; good until 2106.
        // if we are still using byond in 2106, something has gone seriously wrong and we are in a doomed timeline.
        let secs = duration.as_secs() as u32;
        let mut micros = duration.subsec_micros();

        // Fixed 17-byte stack buffer holds up to 10-digit u32 seconds + ".uuuuuu".
        let mut buffer = [b'0'; 17];
        let mut pos = if secs == 0 {
            1
        } else {
            let mut s = secs;
            let mut p = 0;
            while s > 0 {
                // SAFETY: `u32::MAX` is 10 decimal digits, so `p` is always < 10.
                unsafe { std::hint::assert_unchecked(p < 10) };
                buffer[9 - p] = (s % 10) as u8 + b'0';
                s /= 10;
                p += 1;
            }
            if p < 10 {
                buffer.copy_within(10 - p..10, 0);
            }
            p
        };

        buffer[pos] = b'.';
        pos += 1;

        for i in (0..6).rev() {
            buffer[pos + i] = (micros % 10) as u8 + b'0';
            micros /= 10;
        }
        pos += 6;
        if pos < buffer.len() {
            buffer[pos] = 0;
        }

        Some(buffer)
    }
);

byond_fn!(
    fn formatted_timestamp(format, offset) {
        format_timestamp(format, offset)
    }
);

fn format_timestamp(format: &str, offset: &str) -> Option<String> {
    let utc = Utc::now();
    let timezone = if offset.is_empty() {
        // SAFETY: only `formatted_timestamp` calls this, and BYOND only calls that from one thread.
        unsafe { local_offset(utc.timestamp()) }
    } else {
        let offset_seconds = offset.parse::<i32>().ok()?.checked_mul(3600)?;
        FixedOffset::east_opt(offset_seconds)?
    };
    let mut out = String::with_capacity(format.len() + 16);
    utc.with_timezone(&timezone)
        .format(format)
        .write_to(&mut out)
        .ok()?;
    Some(out)
}

byond_fn!(
    fn adjust_date(date, format, adjustment) {
        date_adjustment(date, format, adjustment)
    }
);

fn date_adjustment(date: &str, format: &str, adjustment: &str) -> Option<String> {
    let offset_seconds: TimeDelta =
        TimeDelta::try_milliseconds(adjustment.parse::<i64>().ok()?.checked_mul(100)?)?;
    let datetime: DateTime<FixedOffset> = DateTime::parse_from_str(date, format).ok()?;
    let adjusted_datetime: DateTime<FixedOffset> = datetime.checked_add_signed(offset_seconds)?;
    let mut out = String::with_capacity(date.len());
    adjusted_datetime.format(format).write_to(&mut out).ok()?;
    Some(out)
}

byond_fn!(
    fn convert_date_format(date, old_format, new_format) {
        format_conversion(date, old_format, new_format)
    }
);

fn format_conversion(date: &str, old_format: &str, new_format: &str) -> Option<String> {
    let datetime = DateTime::parse_from_str(date, old_format).ok()?;
    let mut out = String::with_capacity(new_format.len() + 16);
    datetime.format(new_format).write_to(&mut out).ok()?;
    Some(out)
}
