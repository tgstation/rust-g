use crate::error::Error;
use std::{
    backtrace::Backtrace,
    borrow::Cow,
    cell::RefCell,
    ffi::{CStr, CString},
    fs::OpenOptions,
    io::Write,
    os::raw::{c_char, c_int},
    slice,
    sync::Once,
};

static SET_HOOK: Once = Once::new();
static EMPTY_STRING: c_char = 0;
thread_local! {
    static RETURN_STRING: RefCell<CString> = RefCell::new(CString::default());
}

pub unsafe fn parse_args<'a>(argc: c_int, argv: *const *const c_char) -> Vec<Cow<'a, str>> {
    if argc == 0 || argv.is_null() {
        return Vec::new();
    }
    unsafe {
        slice::from_raw_parts(argv, argc as usize)
            .iter()
            .map(|ptr| CStr::from_ptr(*ptr))
            .map(|cstr| cstr.to_string_lossy())
            .collect()
    }
}

pub fn byond_return(value: Option<Vec<u8>>) -> *const c_char {
    match value {
        None => &EMPTY_STRING,
        Some(vec) if vec.is_empty() => &EMPTY_STRING,
        Some(vec) => RETURN_STRING.with(|cell| {
            // Panicking over an FFI boundary is bad form, so if a NUL ends up
            // in the result, just truncate.
            let cstring = match CString::new(vec) {
                Ok(s) => s,
                Err(e) => {
                    let (pos, mut vec) = (e.nul_position(), e.into_vec());
                    vec.truncate(pos);
                    CString::new(vec).unwrap_or_default()
                }
            };
            cell.replace(cstring);
            cell.borrow().as_ptr()
        }),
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
            $crate::byond::byond_return(closure().map(From::from))
        }
    };

    (fn $name:ident($($arg:ident),* $(, ...$rest:ident)?) $body:block) => {
        #[unsafe(no_mangle)]
        #[allow(clippy::missing_safety_doc)]
        pub unsafe extern "C" fn $name(
            _argc: ::std::os::raw::c_int, _argv: *const *const ::std::os::raw::c_char
        ) -> *const ::std::os::raw::c_char {
            let __args = unsafe { $crate::byond::parse_args(_argc, _argv) };

            let mut __argn = 0;
            $(
                let $arg: &str = __args.get(__argn).map_or("", |cow| &*cow);
                __argn += 1;
            )*
            $(
                let $rest = __args.get(__argn..).unwrap_or(&[]);
            )?

            let closure = || ($body);
            $crate::byond::byond_return(closure().map(From::from))
        }
    };
}

// Easy version checker. It's in this file so it is always included
byond_fn!(
    fn get_version() {
        Some(env!("CARGO_PKG_VERSION"))
    }
);

byond_fn!(
    fn rustg_shutdown(timeout_seconds) {
        Some(crate::shutdown::poll(timeout_seconds))
    }
);

/// Print any panics before exiting.
pub fn set_panic_hook() {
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
                .map(|payload| payload.to_string())
                .or_else(|| panic_info.payload().downcast_ref::<String>().cloned())
            {
                Some(pl) => pl,
                None => {
                    eprintln!("panic_hook: Failed to extract panic payload");
                    return;
                }
            };

            match file.write_all(payload.as_bytes()) {
                Ok(_) => {}
                Err(err) => {
                    eprintln!("panic_hook: Failed to write error payload: {err:?}");
                    return;
                }
            };

            match file.write_all(Backtrace::capture().to_string().as_bytes()) {
                Ok(_) => {}
                Err(err) => {
                    eprintln!("panic_hook: Failed to extract backtrace: {err:?}");
                }
            };
        }))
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
            let message: Option<String> = e
                .downcast_ref::<&'static str>()
                .map(|payload| payload.to_string())
                .or_else(|| e.downcast_ref::<String>().cloned());
            Err(Error::Panic(
                message
                    .unwrap_or(String::from(
                        "Failed to stringify panic! Check rustg-panic.log!",
                    ))
                    .to_owned(),
            ))
        }
    }
}

#[cfg(all(test, feature = "jobs", feature = "rayon"))]
#[test]
fn shutdown_joins_late_rayon_work_even_after_a_panic() {
    use crate::{jobs, parallel, shutdown};
    use std::{
        sync::{Arc, mpsc},
        time::Duration,
    };

    let (release, wait) = mpsc::channel();
    let token = Arc::new(());
    let worker = Arc::downgrade(&token);
    let id = jobs::start(move || {
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        parallel::run(move || {
            thread_local! {
                static TOKEN: RefCell<Option<Arc<()>>> = const { RefCell::new(None) };
            }
            TOKEN.set(Some(token));
        })
        .unwrap();
        "result".to_owned()
    });
    let panic_id = jobs::start(|| panic!("job failed"));
    assert_eq!(shutdown::poll(""), "Pending");
    assert_eq!(shutdown::poll("0"), "Timed out");
    assert!(parallel::run(|| ()).is_err());
    assert_eq!(jobs::check(&id), "NO RESULTS YET");
    assert_eq!(jobs::start(String::new), "SHUTTING DOWN");
    #[cfg(any(feature = "http", feature = "redis_pubsub"))]
    assert!(jobs::start_background(|| {}).is_err());

    release.send(()).unwrap();
    assert_eq!(shutdown::wait_for_shutdown(), "Worker panicked");
    assert!(worker.upgrade().is_none(), "Rayon thread locals survived");
    assert_eq!(jobs::check(&id), "result");
    assert_eq!(jobs::check(&id), "NO SUCH JOB");
    assert_eq!(jobs::check(&panic_id), "JOB PANICKED");

    let next = jobs::try_start(String::new).unwrap();
    assert_eq!(shutdown::wait_for_shutdown(), "Ok");
    assert_eq!(jobs::check(&next), "");
    parallel::run(|| assert!(rayon::current_thread_index().is_some())).unwrap();
    assert_eq!(shutdown::wait_for_shutdown(), "Ok");
}
