use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::OnceLock;

static RUST_G_DM_COPY_RESULT: OnceLock<Result<(), String>> = OnceLock::new();

#[cfg(feature = "dice")]
#[test]
fn dice() {
    run_dm_tests("dice", false);
}

#[cfg(feature = "ed25519")]
#[test]
fn ed25519() {
    run_dm_tests("ed25519", false);
}

#[cfg(feature = "git")]
#[test]
fn git() {
    run_dm_tests("git", true);
}

#[cfg(feature = "hash")]
#[test]
fn hash() {
    run_dm_tests("hash", false);
}

#[cfg(feature = "sqlite")]
#[test]
fn sqlite() {
    run_dm_tests("sqlite", false);
}

#[cfg(feature = "toml")]
#[test]
fn toml() {
    run_dm_tests("toml", false);
}

#[cfg(feature = "url")]
#[test]
fn url() {
    run_dm_tests("url", false);
}

#[cfg(all(
    feature = "iconforge",
    feature = "dmi",
    feature = "file",
    feature = "time"
))]
pub mod iconforge;

/**
 * Find a valid BYOND bin path on the system.
 */
fn find_byond() -> String {
    match std::env::var("BYOND_BIN") {
        Ok(bin) => bin,
        Err(_) => {
            let paths = vec![
                "C:/Program Files (x86)/BYOND/bin",
                "C:/Program Files/BYOND/bin",
            ];
            let mut found_path = None;
            for path in paths {
                if let Ok(exists) = fs::exists(Path::new(path)) {
                    if exists {
                        found_path = Some(path.to_string());
                        break;
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            }
            found_path.expect("Could not find environment variable BYOND_BIN, or any valid installation path for BYOND.")
        }
    }
}

fn use_byond_executable<F>(byond_bin: &str, windows: &str, linux: &str, command: F) -> Output
where
    F: Fn(&mut Command) -> &mut Command,
{
    if cfg!(target_os = "linux") {
        let byondexec = format!("{byond_bin}/byondexec");
        let linux_full = format!("{byond_bin}/{linux}");
        command(Command::new("bash").arg(&byondexec).arg(&linux_full))
            .output()
            .unwrap()
    } else {
        let windows_full = format!("{byond_bin}/{windows}.exe");
        let path = Path::new(&windows_full);
        if !fs::exists(path).unwrap_or(false) {
            panic!(
                "BYOND executable not found at: {}\nBYOND_BIN is set to: {}\nPlease install BYOND or set the BYOND_BIN environment variable correctly.",
                windows_full, byond_bin
            );
        }
        command(&mut Command::new(&windows_full))
            .output()
            .unwrap_or_else(|_| panic!("Failed to execute BYOND command: {}", windows_full))
    }
}

fn compile_and_run_dme(name: &str, rust_g_lib_path: &str, chdir: Option<&str>) -> Output {
    let byond_bin = find_byond();

    let dme = format!("tests/dm/{name}.dme");
    let dmb = format!("tests/dm/{name}.dmb");

    let output = use_byond_executable(&byond_bin, "dm", "DreamMaker", |c| c.arg(&dme));
    dump(&output);
    generic_check(&output);

    let output = use_byond_executable(&byond_bin, "dd", "DreamDaemon", |c| {
        c.arg(&dmb)
            .arg("-trusted")
            .arg("-cd")
            .arg(chdir.unwrap_or("."))
            .env("RUST_G", rust_g_lib_path)
    });

    // Cleanup
    let _ = std::fs::remove_file(&dmb);
    let _ = std::fs::remove_file(format!("tests/dm/{name}.rsc"));
    let _ = std::fs::remove_file(format!("tests/dm/{name}.dyn.rsc"));
    let _ = std::fs::remove_file(format!("tests/dm/{name}.lk"));
    let _ = std::fs::remove_file(format!("tests/dm/{name}.int"));

    dump(&output);
    generic_check(&output);
    output
}

/**
 * Find the rust_g binary and DMSRC and copy them into the test run directory
 */
fn find_and_copy_rustg_lib(test_name: &str) -> (String, &'static str, &'static str) {
    let profile = if cfg!(debug_assertions) {
        "debug"
    } else {
        "release"
    };
    let target_dir = if cfg!(target_os = "linux") {
        "i686-unknown-linux-gnu"
    } else {
        "i686-pc-windows-msvc"
    };
    let rustg_lib_fname = if cfg!(target_os = "linux") {
        "librust_g.so"
    } else {
        "rust_g.dll"
    };
    let rustg_lib_source_path = format!("target/{target_dir}/{profile}/{rustg_lib_fname}");
    println!("Source RUST_G path: {rustg_lib_source_path}");
    match fs::exists(Path::new(&rustg_lib_source_path)) {
        Ok(exists) => {
            if !exists {
                panic!(
                    "Source RUST_G path does not exist! Try rebuilding the project with the corresponding target and debug or release mode."
                )
            }
        }
        Err(err) => panic!("Error accessing source rust_g path! {err}"),
    }

    // use a per-test copy of the shared library to avoid races between parallel tests
    let test_dir = format!("tests/dm/run_{test_name}");
    fs::create_dir_all(&test_dir).unwrap();

    let rustg_lib_path = format!("{test_dir}/{rustg_lib_fname}");
    let _ = fs::remove_file(&rustg_lib_path);
    if fs::hard_link(&rustg_lib_source_path, &rustg_lib_path).is_err() {
        fs::copy(&rustg_lib_source_path, &rustg_lib_path).unwrap_or_else(|e| {
            panic!(
                "Failed to copy {} to {}: {:?}",
                rustg_lib_source_path, rustg_lib_path, e
            );
        });
    }

    // rust_g.dm goes in tests/dm/ where the .dme files can #include it
    let rustg_dm_path = "tests/dm/rust_g.dm";
    let rustg_dm_source = "target/rust_g.dm";
    let copy_result = RUST_G_DM_COPY_RESULT.get_or_init(|| {
        if !fs::exists(Path::new(rustg_dm_source)).unwrap_or(false) {
            return Err(format!(
                "rust_g.dm source file does not exist at: {}",
                rustg_dm_source
            ));
        }

        fs::copy(rustg_dm_source, rustg_dm_path)
            .map(|_| {
                println!("Successfully copied rust_g.dm");
            })
            .map_err(|e| {
                format!(
                    "Failed to copy {} to {}: {:?}",
                    rustg_dm_source, rustg_dm_path, e
                )
            })
    });

    if let Err(err) = copy_result {
        panic!("{err}");
    }

    (rustg_lib_path, rustg_lib_fname, rustg_dm_path)
}

fn run_dm_tests(name: &str, use_repo_root: bool) {
    unsafe { std::env::remove_var("RUST_BACKTRACE") };

    let (rustg_lib_path, rustg_lib_fname, _rustg_dm_path) = find_and_copy_rustg_lib(name);

    let output = compile_and_run_dme(
        name,
        if use_repo_root {
            &rustg_lib_path
        } else {
            rustg_lib_fname
        },
        if use_repo_root {
            Some(env!("CARGO_MANIFEST_DIR"))
        } else {
            None
        },
    );
    runtime_check(&output);
}

fn dump(output: &Output) {
    print!("{}", String::from_utf8_lossy(&output.stdout));
    eprint!("{}", String::from_utf8_lossy(&output.stderr));
}

fn generic_check(output: &Output) {
    if !output.status.success() {
        panic!("process exited with {:?}", output.status);
    }
}

fn runtime_check(output: &Output) {
    for line in output.stderr.split(|&c| c == b'\n') {
        if line.starts_with(b"runtime error: ") {
            panic!("{}", String::from_utf8_lossy(line));
        }
    }
}
