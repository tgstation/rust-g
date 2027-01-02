#![forbid(unsafe_op_in_unsafe_fn)]
#![cfg_attr(
    all(windows, not(all(target_vendor = "pc", target_env = "msvc"))),
    allow(clippy::missing_const_for_thread_local)
)] // see https://github.com/rust-lang/rust-clippy/issues/13422

#[macro_use]
mod byond;
#[allow(dead_code)]
mod error;

#[cfg(feature = "jobs")]
mod jobs;
#[cfg(any(feature = "log", feature = "time"))]
mod local_offset;

#[cfg(feature = "acreplace")]
pub mod acreplace;
#[cfg(feature = "cave_system_generator")]
pub mod cave_system_generator;
#[cfg(feature = "cellularnoise")]
pub mod cellularnoise;
#[cfg(feature = "dbpnoise")]
pub mod dbpnoise;
#[cfg(feature = "dice")]
pub mod dice;
#[cfg(feature = "dmi")]
pub mod dmi;
#[cfg(feature = "ed25519")]
pub mod ed25519;
#[cfg(feature = "file")]
pub mod file;
#[cfg(feature = "git")]
pub mod git;
#[cfg(feature = "hash")]
pub mod hash;
#[cfg(feature = "http")]
pub mod http;
#[cfg(feature = "iconforge")]
pub mod iconforge;
#[cfg(feature = "json")]
pub mod json;
#[cfg(feature = "log")]
pub mod log;
#[cfg(feature = "noise")]
pub mod noise;
#[cfg(feature = "pathfinder")]
pub mod pathfinder;
#[cfg(feature = "poissonnoise")]
pub mod poissonnoise;
#[cfg(feature = "redis_pubsub")]
pub mod redis_pubsub;
#[cfg(feature = "redis_reliablequeue")]
pub mod redis_reliablequeue;
#[cfg(feature = "sanitize")]
pub mod sanitize;
#[cfg(feature = "sound_len")]
pub mod sound_len;
#[cfg(feature = "sql")]
pub mod sql;
#[cfg(feature = "sqlite")]
pub mod sqlite;
#[cfg(feature = "time")]
pub mod time;
#[cfg(feature = "toml")]
pub mod toml;
#[cfg(feature = "unzip")]
pub mod unzip;
#[cfg(feature = "url")]
pub mod url;
#[cfg(feature = "uuid")]
pub mod uuid;
#[cfg(feature = "worleynoise")]
pub mod worleynoise;

#[cfg(all(not(target_pointer_width = "32"), not(feature = "allow_non_32bit")))]
compile_error!(
    "Compiling for non-32bit is not allowed without enabling the `allow_non_32bit` feature."
);
