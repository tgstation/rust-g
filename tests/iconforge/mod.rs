use super::run_dm_tests;
use dmi::{
    error::DmiError,
    icon::{Icon, IconState},
};
use image::RgbaImage;
use rayon::iter::{IndexedParallelIterator, IntoParallelRefIterator, ParallelIterator};
use std::{
    fs::{File, read_dir},
    io::BufReader,
    path::Path,
    sync::{Arc, Mutex},
};

const SHEET_SIZES: &str = "iconforge_sizes.txt";

#[test]
fn iconforge() {
    let tmp = Path::new("tests/dm/tmp");
    tmp_cleanup(tmp);
    // Generate icons for comparison
    run_dm_tests("iconforge", false);
    // Compare said icons
    unsafe { std::env::set_var("RUST_BACKTRACE", "1") };
    let sizes =
        std::fs::read_to_string(tmp.join(SHEET_SIZES)).expect("missing IconForge sheet sizes");
    assert!(
        !sizes.trim().is_empty(),
        "no IconForge sheet sizes requested"
    );

    let mut differences = Vec::new();
    for size in sizes.lines() {
        let dm = tmp.join(format!("iconforge_dm_{size}.dmi"));
        let rustg = tmp.join(format!("iconforge_rustg_{size}.dmi"));
        let headless = tmp.join(format!("headless_iconforge_rustg_{size}.dmi"));
        for (reference, output) in [(&dm, &rustg), (&rustg, &headless)] {
            if let Some(diff) = compare_dmis(reference, output) {
                differences.push(format!(
                    "icon {} differs from {}:\n{diff}",
                    output.display(),
                    reference.display()
                ));
            }
        }
    }
    // Compare BYOND's copied version of a valid headless icon states
    if let Some(diff) = compare_dmis(
        Path::new("tests/dm/tmp/iconforge_valid_headless_copied.dmi"),
        Path::new("tests/dm/tmp/iconforge_valid_headless.dmi"),
    ) {
        differences.push(format!(
            "icon tests/dm/tmp/iconforge_valid_headless.dmi differs from tests/dm/tmp/iconforge_valid_headless_copied.dmi:\n{diff}",
        ));
    }
    // Compare gags icons
    if let Some(diff) = compare_dmis(
        Path::new("tests/dm/rsc/iconforge_gags_dm.dmi"),
        Path::new("tests/dm/tmp/iconforge_gags_rustg.dmi"),
    ) {
        differences.push(format!(
            "icon tests/dm/tmp/iconforge_gags_rustg.dmi differs from tests/dm/rsc/iconforge_gags_dm.dmi:\n{diff}"
        ));
    }
    if !differences.is_empty() {
        panic!(
            "icons were found to differ:\n\n---\n{}",
            differences.join("\n\n---\n")
        )
    } else {
        println!("no icons differ!");
        tmp_cleanup(tmp);
    }
}

fn tmp_cleanup(tmp: &Path) {
    std::fs::create_dir_all(tmp).unwrap();
    for entry in read_dir(tmp).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        // Windows can open a stale sheet even if its filename differs in case.
        #[cfg(windows)]
        let name = name.to_ascii_lowercase();
        if name == SHEET_SIZES
            || (name.ends_with(".dmi")
                && (name.starts_with("iconforge_") || name.starts_with("headless_iconforge_")))
        {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
}

fn compare_dmis(dm_path: &Path, rustg_path: &Path) -> Option<String> {
    println!(
        "Comparing {} and {}",
        dm_path.display(),
        rustg_path.display()
    );
    let differences: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let dm_icon = dmi_from_path(dm_path).unwrap();
    let rustg_icon = dmi_from_path(rustg_path).unwrap();
    if (dm_icon.width, dm_icon.height) != (rustg_icon.width, rustg_icon.height) {
        return Some(format!(
            "DMI dimensions differ: dm {}x{}, rust-g {}x{}",
            dm_icon.width, dm_icon.height, rustg_icon.width, rustg_icon.height
        ));
    }
    dm_icon.states.par_iter().for_each(|dm_state| {
        if let Some(rustg_state) = rustg_icon
            .states
            .iter()
            .find(|rustg_state| rustg_state.name == dm_state.name)
        {
            if let Some(diff) = compare_states(dm_state, rustg_state) {
                differences
                    .lock()
                    .unwrap()
                    .push(format!("icon state {}:\n{diff}\n", dm_state.name));
            }
        } else {
            differences.lock().unwrap().push(format!(
                "icon state {}:\ndoes not exist in rustg\n",
                dm_state.name
            ));
        }
    });
    if dm_icon
        .states
        .iter()
        .map(|state| &state.name)
        .collect::<Vec<&String>>()
        != rustg_icon
            .states
            .iter()
            .map(|state| &state.name)
            .collect::<Vec<&String>>()
    {
        differences
            .lock()
            .unwrap()
            .push(String::from("icon state order differs\n"));
    }
    for rustg_state in &rustg_icon.states {
        if !dm_icon
            .states
            .iter()
            .any(|dm_state| dm_state.name == rustg_state.name)
        {
            differences.lock().unwrap().push(format!(
                "icon state {}:\ndoes not exist in dm",
                rustg_state.name
            ));
        }
    }
    let diffs_unlocked = differences.lock().unwrap();
    if diffs_unlocked.is_empty() {
        None
    } else {
        Some(diffs_unlocked.join("\n"))
    }
}

fn compare_states(dm_state: &IconState, rustg_state: &IconState) -> Option<String> {
    let mut differences: Vec<String> = Vec::new();

    if dm_state.dirs != rustg_state.dirs {
        differences.push(format!(
            "DIRS: dm: {} - rustg: {}",
            dm_state.dirs, rustg_state.dirs
        ));
    }

    if dm_state.frames != rustg_state.frames {
        differences.push(format!(
            "FRAMES: dm: {} - rustg: {}",
            dm_state.frames, rustg_state.frames
        ));
    }

    if dm_state.movement != rustg_state.movement {
        differences.push(format!(
            "MOVEMENT FLAG: dm: {} - rustg: {}",
            dm_state.movement, rustg_state.movement
        ));
    }

    if dm_state.rewind != rustg_state.rewind {
        differences.push(format!(
            "REWIND FLAG: dm: {} - rustg: {}",
            dm_state.rewind, rustg_state.rewind
        ));
    }

    if dm_state.loop_flag != rustg_state.loop_flag {
        differences.push(format!(
            "LOOP FLAG: dm: {:?} - rustg: {:?}",
            dm_state.loop_flag, rustg_state.loop_flag
        ));
    }

    if dm_state.delay != rustg_state.delay {
        differences.push(format!(
            "DELAYS: dm: {:?} - rustg: {:?}",
            dm_state.delay, rustg_state.delay
        ));
    }

    let dm_images_len = dm_state.images.len();
    let rustg_images_len = rustg_state.images.len();
    if dm_images_len != rustg_images_len {
        differences.push(format!(
            "IMAGE COUNT: dm: {dm_images_len} - rustg: {rustg_images_len}"
        ));
    } else {
        compare_images(
            &mut differences,
            &dm_state.images,
            &rustg_state.images,
            dm_state.dirs,
        );
    }

    if differences.is_empty() {
        None
    } else {
        Some(differences.join("\n"))
    }
}

fn compare_images(
    differences: &mut Vec<String>,
    dm_images: &Vec<RgbaImage>,
    rustg_images: &Vec<RgbaImage>,
    dirs: u8,
) {
    let safe_diffs = Arc::new(Mutex::new(Vec::<String>::new()));
    dm_images.par_iter().zip(rustg_images).enumerate().for_each(
        |(image_index, (dm_image, rustg_image))| {
            let mut image_differences: Vec<String> = Vec::new();
            let mut break_now = false;
            for x in 0..dm_image.width() {
                if break_now {
                    break;
                }
                for y in 0..dm_image.height() {
                    let dm_pixel = dm_image.get_pixel(x, y);
                    let rustg_pixel = rustg_image.get_pixel(x, y);
                    let r_diff = (dm_pixel[0] as i32 - rustg_pixel[0] as i32).abs();
                    let g_diff = (dm_pixel[1] as i32 - rustg_pixel[1] as i32).abs();
                    let b_diff = (dm_pixel[2] as i32 - rustg_pixel[2] as i32).abs();
                    let a_diff = (dm_pixel[3] as i32 - rustg_pixel[3] as i32).abs();
                    // allow off-by-two because literally who can tell
                    if r_diff <= 2 && g_diff <= 2 && b_diff <= 2 && a_diff <= 2 {
                        continue;
                    }
                    // RGB might differ on empty pixels, but it doesn't matter
                    if dm_pixel[3] == 0 && rustg_pixel[3] == 0 {
                        continue;
                    }
                    let mut channels = String::with_capacity(4);
                    channels.push_str(if r_diff > 2 { "R" } else { "#" });
                    channels.push_str(if g_diff > 2 { "G" } else { "#" });
                    channels.push_str(if b_diff > 2 { "B" } else { "#" });
                    channels.push_str(if a_diff > 2 { "A" } else { "#" });
                    if image_differences.len() < 7 {
                        image_differences.push(format!("({x},{y}:{channels})"));
                    } else if image_differences.len() == 7 {
                        image_differences.push(String::from("..."));
                        break_now = true;
                        break;
                    }
                }
            }
            if !image_differences.is_empty() {
                let all_coordinates = image_differences.join(";");
                safe_diffs.lock().unwrap().push(format!(
                    "{} at pixels: {all_coordinates}",
                    image_name_from_index(image_index, dirs)
                ));
            }
        },
    );
    differences.append(&mut safe_diffs.lock().unwrap().clone());
}

fn image_name_from_index(index: usize, dirs: u8) -> String {
    let frame = index / dirs as usize + 1;
    let dir_order = index % dirs as usize;
    let dir = dmi::icon::DIR_ORDERING[dir_order];
    format!("dir={dir} frame={frame}")
}

fn dmi_from_path(path: &Path) -> Result<Icon, DmiError> {
    let icon_file =
        File::open(path).unwrap_or_else(|err| panic!("could not open {}: {err}", path.display()));
    let reader = BufReader::new(icon_file);
    Icon::load(reader)
}
