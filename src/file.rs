use crate::{
    byond::{GameThreadOnly, MAX_KEPT_CAPACITY},
    error::Result,
};
use bstr::ByteSlice;
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::Path,
};

const READ_BUF_SIZE: usize = 64 * 1024;
static LINE_READ_BUF: GameThreadOnly<[u8; READ_BUF_SIZE]> = GameThreadOnly::new([0; READ_BUF_SIZE]);
static READ_BUF: GameThreadOnly<String> = GameThreadOnly::new(String::new());
static STRIPPED_BUF: GameThreadOnly<Vec<u8>> = GameThreadOnly::new(Vec::new());

byond_fn!(fn file_read(path) {
    // SAFETY: BYOND only calls us from one thread, and `byond_return` copies the returned slice
    // into `RETURN_BUFFER` before returning.
    let read_buf = unsafe { READ_BUF.get_mut() };
    let stripped_buf = unsafe { STRIPPED_BUF.get_mut() };
    read(path, read_buf, stripped_buf).ok()
});

byond_fn!(fn file_exists(path) {
    Some(if Path::new(path).exists() { "true" } else { "false" })
});

byond_fn!(fn file_write(data, path) {
    write(data, path).err().map(|e| e.to_string())
});

byond_fn!(fn file_append(data, path) {
    append(data, path).err().map(|e| e.to_string())
});

byond_fn!(fn file_get_line_count(path) {
    Some(get_line_count(path).ok()?.to_string())
});

byond_fn!(fn file_seek_line(path, line) {
    seek_line(path, line.parse::<usize>().ok()?)
});

fn read<'a>(
    path: &str,
    read_buf: &'a mut String,
    stripped_buf: &'a mut Vec<u8>,
) -> Result<&'a [u8]> {
    let mut file = File::open(path)?;
    read_buf.clear();
    if read_buf.capacity() > MAX_KEPT_CAPACITY {
        read_buf.shrink_to(MAX_KEPT_CAPACITY);
    }
    read_buf.reserve(file.metadata()?.len() as usize);
    file.read_to_string(read_buf)?;

    let bytes = read_buf.as_bytes();
    if bytes.find_byte(b'\r').is_none() {
        return Ok(bytes);
    }

    stripped_buf.clear();
    if stripped_buf.capacity() > MAX_KEPT_CAPACITY {
        stripped_buf.shrink_to(MAX_KEPT_CAPACITY);
    }
    stripped_buf.reserve(bytes.len());
    bytes.replace_into("\r", "", stripped_buf);
    Ok(stripped_buf.as_slice())
}

fn write(data: &str, path: &str) -> Result<usize> {
    let path: &Path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    // basically, this is just like, in case the filesystem has an issue, we won't nuke the original file if there is one
    // write to tmp file first - then rename it to original filename if everything succeeds
    let tmp_path = path.with_extension("tmp");
    let mut file = File::create(&tmp_path)?;
    file.write_all(data.as_bytes())?;
    file.sync_all()?;

    std::fs::rename(&tmp_path, path)?;
    Ok(data.len())
}

fn append(data: &str, path: &str) -> Result<usize> {
    let path: &Path = path.as_ref();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut file = OpenOptions::new().append(true).create(true).open(path)?;
    file.write_all(data.as_bytes())?;
    file.sync_all()?;

    Ok(data.len())
}

#[inline]
fn count_newlines(chunk: &[u8]) -> usize {
    let mut count = 0usize;
    for &b in chunk {
        count += usize::from(b == b'\n');
    }
    count
}

fn get_line_count(path: &str) -> Result<u32> {
    let mut file = File::open(path)?;
    // SAFETY: BYOND only calls us from one thread.
    let buf = unsafe { LINE_READ_BUF.get_mut() };
    let mut lines: u32 = 0;
    let mut last_byte: Option<u8> = None;
    loop {
        let n = file.read(buf)?;
        if n == 0 {
            break;
        }
        let chunk = &buf[..n];
        lines += count_newlines(chunk) as u32;
        last_byte = Some(chunk[n - 1]);
    }
    if let Some(b) = last_byte
        && b != b'\n'
    {
        lines += 1;
    }
    Ok(lines)
}

fn seek_line(path: &str, target_line: usize) -> Option<String> {
    let mut file = File::open(path).ok()?;
    // SAFETY: BYOND only calls us from one thread.
    let read_buf = unsafe { LINE_READ_BUF.get_mut() };
    let mut out = Vec::new();
    let mut remaining = target_line;
    let mut saw_target = false;
    loop {
        let n = file.read(read_buf).ok()?;
        if n == 0 {
            break;
        }
        let mut chunk = &read_buf[..n];
        if remaining > 0 {
            let count = count_newlines(chunk);
            if count < remaining {
                remaining -= count;
                continue;
            }
            for (i, &b) in chunk.iter().enumerate() {
                if b == b'\n' {
                    remaining -= 1;
                    if remaining == 0 {
                        chunk = &chunk[i + 1..];
                        break;
                    }
                }
            }
        }
        if chunk.is_empty() {
            continue;
        }
        saw_target = true;
        if let Some(nl) = chunk.iter().position(|&b| b == b'\n') {
            out.extend_from_slice(&chunk[..nl]);
            break;
        }
        out.extend_from_slice(chunk);
    }
    if !saw_target {
        return None;
    }
    if out.last() == Some(&b'\r') {
        out.pop();
    }
    String::from_utf8(out).ok()
}
