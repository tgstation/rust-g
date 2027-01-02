use crate::{
    byond::{GameThreadOnly, MAX_KEPT_CAPACITY},
    error::{Error, Result},
    local_offset::local_offset,
};
use chrono::{Datelike, Timelike, Utc};
use chrono_tz::Tz;
use std::{
    collections::BTreeMap,
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
};

// BTreeMap because HashMap::new() isn't const.
static FILE_MAP: GameThreadOnly<BTreeMap<OsString, File>> = GameThreadOnly::new(BTreeMap::new());
static MESSAGE_BUF: GameThreadOnly<Vec<u8>> = GameThreadOnly::new(Vec::new());

byond_fn!(fn log_write(path, data, format, timezone) {
    // SAFETY: BYOND only calls us from one thread, and nothing in `write` calls back into us.
    let files = unsafe { FILE_MAP.get_mut() };
    let message = unsafe { MESSAGE_BUF.get_mut() };
    write(files, message, path, data, format, timezone).err().map(|e| e.to_string())
});

byond_fn!(
    fn log_close_all() {
        // SAFETY: BYOND only calls us from one thread, so nobody else is using these.
        unsafe { FILE_MAP.get_mut() }.clear();
        let message = unsafe { MESSAGE_BUF.get_mut() };
        message.clear();
        message.shrink_to(MAX_KEPT_CAPACITY);
        Some("")
    }
);

fn write(
    files: &mut BTreeMap<OsString, File>,
    message: &mut Vec<u8>,
    path: &str,
    data: &str,
    format: &str,
    timezone: &str,
) -> Result<()> {
    let timezone: Option<Tz> = match timezone {
        "" => Some(Tz::UTC),
        "Local" => None,
        name => Some(
            name.parse()
                .map_err(|_| Error::InvalidTimezone(name.to_owned()))?,
        ),
    };

    // look it up first, so an already open file doesn't need an owned copy of the path
    let file = match files.get_mut(OsStr::new(path)) {
        Some(file) => file,
        None => files.entry(path.into()).or_insert(open(Path::new(path))?),
    };

    if format == "false" {
        // Write the data to the file with no accoutrements.
        file.write_all(data.as_bytes())?;
    } else {
        // File isn't buffered, so writing pieces directly does a syscall per piece.
        // Build the whole message in a reusable buffer and write it in one go.
        message.clear();
        if message.capacity() > MAX_KEPT_CAPACITY {
            message.shrink_to(MAX_KEPT_CAPACITY);
        }
        message.reserve(data.len() + 27);

        let utc = Utc::now();
        let dt = match timezone {
            Some(Tz::UTC) => utc.naive_utc(),
            Some(tz) => utc.with_timezone(&tz).naive_local(),
            None => {
                // SAFETY: only `log_write` calls this, and BYOND only calls that from one thread.
                let offset = unsafe { local_offset(utc.timestamp()) };
                utc.with_timezone(&offset).naive_local()
            }
        };

        // Format fields directly to skip chrono's strftime parser and DelayedFormat's String alloc.
        write!(
            message,
            "[{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}] ",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute(),
            dt.second(),
            (dt.nanosecond() / 1_000_000) % 1000,
        )?;

        let mut iter = data.split('\n');
        if let Some(first) = iter.next() {
            message.extend_from_slice(first.as_bytes());
            message.push(b'\n');
        }
        for line in iter {
            message.extend_from_slice(b" - ");
            message.extend_from_slice(line.as_bytes());
            message.push(b'\n');
        }

        file.write_all(message)?;
    }

    Ok(())
}

fn open(path: &Path) -> Result<File> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    Ok(OpenOptions::new().append(true).create(true).open(path)?)
}
