use crate::error::Error;
use std::{
    backtrace::Backtrace,
    borrow::Cow,
    cell::UnsafeCell,
    ffi::CStr,
    fs::OpenOptions,
    io::Write,
    os::raw::{c_char, c_int},
    ptr, slice,
    sync::Once,
};

static SET_HOOK: Once = Once::new();
static EMPTY_STRING: c_char = 0;

/// A mutable global for stuff that only BYOND's main thread ever touches.
///
/// Do not turn these into a `thread_local!` unless BYOND somehow magically becomes multithreaded,
/// bc that has actual noticeable overhead on Linux, at least.
pub struct GameThreadOnly<T>(UnsafeCell<T>);

// SAFETY: this is a complete fucking lie, but anything using this pinky promises it's only ever used on BYOND's main thread
unsafe impl<T> Sync for GameThreadOnly<T> {}

impl<T> GameThreadOnly<T> {
    pub const fn new(value: T) -> Self {
        Self(UnsafeCell::new(value))
    }

    /// # Safety
    /// Must only be called from BYOND's main thread,
    /// and not while a reference from an earlier call is still in use.
    #[allow(clippy::mut_from_ref)] // that's the whole point, see above
    pub unsafe fn get_mut(&self) -> &mut T {
        unsafe { &mut *self.0.get() }
    }
}

// Reused for every return, since BYOND copies the string before it calls us again.
static RETURN_BUFFER: GameThreadOnly<Vec<u8>> = GameThreadOnly::new(Vec::new());

/// shrink RETURN_BUFFER if the capacity exceeds 1 MB, to avoid memory usage from really big returns
pub(crate) const MAX_KEPT_CAPACITY: usize = 1024 * 1024;

#[allow(dead_code)] // Used depending on feature set
#[cold]
#[inline(never)]
fn decode_non_ascii(bytes: &[u8]) -> Cow<'_, str> {
    String::from_utf8_lossy(bytes)
}

#[allow(dead_code)] // Used depending on feature set
#[inline]
unsafe fn cstr_to_cow<'a>(ptr: *const c_char) -> Cow<'a, str> {
    // SAFETY: caller guarantees `ptr` is non-null and points to a valid NUL-terminated C string.
    let bytes = unsafe { CStr::from_ptr(ptr) }.to_bytes();
    // Avoid an out-of-line call into `String::from_utf8_lossy` on the common ASCII path.
    if bytes.is_ascii() {
        // SAFETY: ASCII is valid UTF-8.
        Cow::Borrowed(unsafe { std::str::from_utf8_unchecked(bytes) })
    } else {
        decode_non_ascii(bytes)
    }
}

#[allow(dead_code)] // Used depending on feature set
#[inline]
pub unsafe fn raw_args<'a>(argc: c_int, argv: *const *const c_char) -> &'a [*const c_char] {
    if argc <= 0 || argv.is_null() {
        return &[];
    }
    // SAFETY: caller guarantees `argv` points to at least `argc` valid pointers.
    unsafe { slice::from_raw_parts(argv, argc as usize) }
}

#[allow(dead_code)] // Used depending on feature set
#[inline]
pub unsafe fn next_arg<'a>(args: &mut slice::Iter<'_, *const c_char>) -> Cow<'a, str> {
    match args.next() {
        Some(&ptr) if !ptr.is_null() => unsafe { cstr_to_cow(ptr) },
        _ => Cow::Borrowed(""),
    }
}

#[allow(dead_code)] // Used by variadic `byond_fn!` arms
pub unsafe fn parse_args_slice<'a>(args: &[*const c_char]) -> Vec<Cow<'a, str>> {
    args.iter()
        .map(|&ptr| {
            if ptr.is_null() {
                Cow::Borrowed("")
            } else {
                unsafe { cstr_to_cow(ptr) }
            }
        })
        .collect()
}

#[allow(dead_code)]
pub unsafe fn parse_args<'a>(argc: c_int, argv: *const *const c_char) -> Vec<Cow<'a, str>> {
    let raw = unsafe { raw_args(argc, argv) };
    if raw.is_empty() {
        return Vec::new();
    }
    unsafe { parse_args_slice(raw) }
}

#[cold]
#[inline(never)]
fn resize_return_buffer(buffer: &mut Vec<u8>, needed: usize) {
    if buffer.capacity() > MAX_KEPT_CAPACITY && needed <= MAX_KEPT_CAPACITY {
        buffer.shrink_to(MAX_KEPT_CAPACITY);
    }
    if needed > buffer.capacity() {
        if needed > MAX_KEPT_CAPACITY {
            buffer.reserve_exact(needed);
        } else {
            buffer.reserve(needed);
        }
    }
}

unsafe fn return_bytes(bytes: &[u8]) -> *const c_char {
    if bytes.is_empty() {
        return &EMPTY_STRING;
    }
    // SAFETY: byond is single-threaded, and only calls anything that uses this from its main thread.
    let buffer = unsafe { RETURN_BUFFER.get_mut() };
    let needed = bytes.len() + 1;
    buffer.clear();
    if buffer.capacity() > MAX_KEPT_CAPACITY || needed > buffer.capacity() {
        resize_return_buffer(buffer, needed);
    }
    // SAFETY: `buffer` is empty with `capacity >= needed`, and `RETURN_BUFFER` is private so
    // `bytes` cannot alias it.
    unsafe {
        let dst = buffer.as_mut_ptr();
        ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        *dst.add(bytes.len()) = 0;
        buffer.set_len(needed);
    }
    buffer.as_ptr().cast()
}

/// # Safety
/// Must only be called from BYOND's main thread.
/// Pray that BYOND actually does what it promises.
#[inline]
pub unsafe fn byond_return(value: Option<impl AsRef<[u8]>>) -> *const c_char {
    match value {
        Some(value) => unsafe { return_bytes(value.as_ref()) },
        None => &EMPTY_STRING,
    }
}

#[macro_export]
macro_rules! byond_fn {
    (fn $name:ident() $body:block) => {
        #[unsafe(no_mangle)]
        #[allow(clippy::missing_safety_doc)]
        pub unsafe extern "C" fn $name(
            _argc: ::std::os::raw::c_int, _argv: *const *const ::std::os::raw::c_char
        ) -> *const ::std::os::raw::c_char {
            $crate::byond::set_panic_hook();
            let closure = || ($body);
            unsafe { $crate::byond::byond_return(closure()) }
        }
    };

    (fn $name:ident($($arg:ident),+ $(,)?) $body:block) => {
        #[unsafe(no_mangle)]
        #[allow(clippy::missing_safety_doc)]
        pub unsafe extern "C" fn $name(
            _argc: ::std::os::raw::c_int, _argv: *const *const ::std::os::raw::c_char
        ) -> *const ::std::os::raw::c_char {
            let mut __raw = unsafe { $crate::byond::raw_args(_argc, _argv) }.iter();
            $(
                let $arg = unsafe { $crate::byond::next_arg(&mut __raw) };
                let $arg: &str = &$arg;
            )+

            let closure = || ($body);
            unsafe { $crate::byond::byond_return(closure()) }
        }
    };

    (fn $name:ident($($arg:ident,)* ...$rest:ident) $body:block) => {
        #[unsafe(no_mangle)]
        #[allow(clippy::missing_safety_doc)]
        pub unsafe extern "C" fn $name(
            _argc: ::std::os::raw::c_int, _argv: *const *const ::std::os::raw::c_char
        ) -> *const ::std::os::raw::c_char {
            let mut __raw = unsafe { $crate::byond::raw_args(_argc, _argv) }.iter();
            $(
                let $arg = unsafe { $crate::byond::next_arg(&mut __raw) };
                let $arg: &str = &$arg;
            )*
            let __rest = unsafe { $crate::byond::parse_args_slice(__raw.as_slice()) };
            let $rest: &[::std::borrow::Cow<'_, str>] = &__rest;

            let closure = || ($body);
            unsafe { $crate::byond::byond_return(closure()) }
        }
    };
}

// Easy version checker. It's in this file so it is always included
byond_fn!(
    fn get_version() {
        Some(env!("CARGO_PKG_VERSION"))
    }
);

/// Print any panics before exiting.
#[inline]
pub fn set_panic_hook() {
    if !SET_HOOK.is_completed() {
        install_panic_hook();
    }
}

#[cold]
#[inline(never)]
fn install_panic_hook() {
    SET_HOOK.call_once(|| {
        let default_panic_handler = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |panic_info| {
            default_panic_handler(panic_info);
            let mut file = match OpenOptions::new()
                .append(true)
                .create(true)
                .open("rustg-panic.log")
            {
                Ok(file) => file,
                Err(res) => {
                    eprintln!("panic_hook: Cannot open file: {res:?}");
                    return;
                }
            };

            let payload = match panic_info
                .payload()
                .downcast_ref::<&'static str>()
                .copied()
                .or_else(|| {
                    panic_info
                        .payload()
                        .downcast_ref::<String>()
                        .map(String::as_str)
                }) {
                Some(pl) => pl,
                None => {
                    eprintln!("panic_hook: Failed to extract panic payload");
                    return;
                }
            };

            if let Err(err) = file.write_all(payload.as_bytes()) {
                eprintln!("panic_hook: Failed to write error payload: {err:?}");
                return;
            }

            if let Err(err) = file.write_all(Backtrace::capture().to_string().as_bytes()) {
                eprintln!("panic_hook: Failed to extract backtrace: {err:?}");
            }
        }));
    });
}

#[allow(dead_code)] // Used depending on feature set
/// Utility for BYOND functions to catch panic unwinds safely and return a Result<String, Error>, as expected.
/// Usage: catch_panic(|| internal_safe_function(arguments))
pub fn catch_panic<F, R>(f: F) -> Result<R, Error>
where
    F: FnOnce() -> R + std::panic::UnwindSafe,
{
    match std::panic::catch_unwind(f) {
        Ok(o) => Ok(o),
        Err(e) => {
            let message = e
                .downcast_ref::<&'static str>()
                .map(|payload| (*payload).to_owned())
                .or_else(|| e.downcast_ref::<String>().cloned());
            Err(Error::Panic(message.unwrap_or_else(|| {
                String::from("Failed to stringify panic! Check rustg-panic.log!")
            })))
        }
    }
}
