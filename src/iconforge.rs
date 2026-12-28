use crate::{byond::catch_panic, jobs, parallel};
use iconforge::core::{gags, image_cache, spritesheet, spritesheet::SpritesheetResult};

byond_fn!(fn iconforge_check(id) {
    Some(jobs::check(id))
});

byond_fn!(
    fn iconforge_cleanup() {
        // Only perform cleanup if no jobs are currently using the icon cache
        if image_cache::CACHE_ACTIVE.load(std::sync::atomic::Ordering::SeqCst) > 0 {
            return Some("Skipped, cache in use");
        }

        image_cache::icon_cache_clear();
        image_cache::image_cache_clear();
        Some("Ok")
    }
);

#[cfg(test)]
#[test]
fn shutdown_rejects_new_iconforge_work() {
    use crate::shutdown;
    use std::{sync::mpsc, time::Duration};

    let (release, wait) = mpsc::channel();
    let job = jobs::start(move || {
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        "done".to_owned()
    });
    assert_eq!(shutdown::poll("0"), "Timed out");
    assert_eq!(cache_valid("", "", ""), "SHUTTING DOWN");
    assert_eq!(generate("", "", "", "", "", ""), "SHUTTING DOWN");
    assert_eq!(load_gags_config("", "", ""), "SHUTTING DOWN");
    release.send(()).unwrap();
    assert_eq!(shutdown::wait_for_shutdown(), "Ok");
    assert_eq!(jobs::check(&job), "done");
}

#[cfg(test)]
#[test]
fn concurrent_cache_validation_does_not_deadlock() {
    let sprites: Vec<_> = (0..2000)
        .map(|i| format!(r#""{i}":{{"icon_file":"a.dmi","icon_state":"","transform":[]}}"#))
        .collect();
    let sprites = format!("{{{}}}", sprites.join(","));
    // The xxh64_fixed hash of the JSON above makes validation traverse the sprites.
    let hash = "63e59ac01998f0ea";
    let ids: Vec<_> = (0..16)
        .map(|_| {
            let sprites = sprites.clone();
            jobs::start(move || cache_valid(hash, "{}", &sprites))
        })
        .collect();
    assert_eq!(crate::shutdown::wait_for_shutdown(), "Ok");
    for id in ids {
        assert!(jobs::check(&id).contains("more DMIs exist"));
    }
}

fn response<E: std::fmt::Display>(result: crate::error::Result<Result<String, E>>) -> String {
    match result {
        Ok(Ok(value)) => value,
        Ok(Err(error)) => error.to_string(),
        Err(error) => error.to_string(),
    }
}

fn generate(
    file_path: &str,
    spritesheet_name: &str,
    sprites: &str,
    hash_icons: &str,
    generate_dmi: &str,
    flatten: &str,
) -> String {
    response(parallel::run(|| {
        spritesheet::spritesheet_multisize_from_universal_icons_str(
            file_path,
            spritesheet_name,
            sprites,
            hash_icons,
            generate_dmi,
            flatten,
        )
    }))
}

byond_fn!(fn iconforge_generate(file_path, spritesheet_name, sprites, hash_icons, generate_dmi, flatten) {
    Some(generate(file_path, spritesheet_name, sprites, hash_icons, generate_dmi, flatten))
});

byond_fn!(fn iconforge_generate_async(file_path, spritesheet_name, sprites, hash_icons, generate_dmi, flatten) {
    let file_path = file_path.to_owned();
    let spritesheet_name = spritesheet_name.to_owned();
    let sprites = sprites.to_owned();
    let hash_icons = hash_icons.to_owned();
    let generate_dmi = generate_dmi.to_owned();
    let flatten = flatten.to_owned();
    Some(jobs::start(move || {
        generate(&file_path, &spritesheet_name, &sprites, &hash_icons, &generate_dmi, &flatten)
    }))
});

byond_fn!(fn iconforge_generate_headless(file_path, sprites, flatten) {
    let result = parallel::run(|| spritesheet::spritesheet_from_universal_icons_str(file_path, sprites, flatten))
        .unwrap_or_else(|error| SpritesheetResult {
            file_path: None,
            width: None,
            height: None,
            error: Some(error.to_string()),
        });
    Some(serde_json::to_string(&result).unwrap_or_else(|_| r#"{"error":"Serde serialization error"}"#.to_owned()))
});

fn cache_valid(input_hash: &str, dmi_hashes: &str, sprites: &str) -> String {
    // IconForge holds the decoded sprite cache mutex across a parallel iterator.
    response(parallel::run_alone(|| {
        spritesheet::cache_valid(input_hash, dmi_hashes, sprites)
    }))
}

byond_fn!(fn iconforge_cache_valid(input_hash, dmi_hashes, sprites) {
    Some(cache_valid(input_hash, dmi_hashes, sprites))
});

byond_fn!(fn iconforge_cache_valid_async(input_hash, dmi_hashes, sprites) {
    let input_hash = input_hash.to_owned();
    let dmi_hashes = dmi_hashes.to_owned();
    let sprites = sprites.to_owned();
    Some(jobs::start(move || cache_valid(&input_hash, &dmi_hashes, &sprites)))
});

fn load_gags_config(config_path: &str, config_json: &str, config_icon_path: &str) -> String {
    if let Err(error) = crate::shutdown::ensure_running() {
        return error.to_string();
    }
    response(catch_panic(|| {
        gags::load_gags_config(config_path, config_json, config_icon_path)
    }))
}

byond_fn!(fn iconforge_load_gags_config(config_path, config_json, config_icon_path) {
    Some(load_gags_config(config_path, config_json, config_icon_path))
});

byond_fn!(fn iconforge_load_gags_config_async(config_path, config_json, config_icon_path) {
    let config_path = config_path.to_owned();
    let config_json = config_json.to_owned();
    let config_icon_path = config_icon_path.to_owned();
    Some(jobs::start(move || load_gags_config(&config_path, &config_json, &config_icon_path)))
});

fn generate_gags(config_path: &str, colors: &str, output_dmi_path: &str) -> String {
    response(parallel::run(|| {
        gags::gags(config_path, colors, output_dmi_path)
    }))
}

byond_fn!(fn iconforge_gags(config_path, colors, output_dmi_path) {
    Some(generate_gags(config_path, colors, output_dmi_path))
});

byond_fn!(fn iconforge_gags_async(config_path, colors, output_dmi_path) {
    let config_path = config_path.to_owned();
    let colors = colors.to_owned();
    let output_dmi_path = output_dmi_path.to_owned();
    Some(jobs::start(move || generate_gags(&config_path, &colors, &output_dmi_path)))
});
