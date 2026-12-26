use crate::{byond::catch_panic, jobs, parallel};
use iconforge::core::{gags, image_cache, spritesheet, spritesheet::SpritesheetResult};
use std::sync::{PoisonError, RwLock, atomic::Ordering};

// IconForge's cache_valid holds the sprite cache mutex during a Rayon loop.
// Take this lock before dispatch so a worker cannot wait for its own mutex.
static SPRITE_CACHE: RwLock<()> = RwLock::new(());

byond_fn!(fn iconforge_check(id) {
    Some(jobs::check(id))
});

byond_fn!(
    fn iconforge_cleanup() {
        Some(cleanup())
    }
);

fn cleanup() -> &'static str {
    // A spritesheet needs its cached images between individual cache accesses.
    let cache = SPRITE_CACHE.try_write();
    if cache.is_err() || image_cache::CACHE_ACTIVE.load(Ordering::SeqCst) > 0 {
        return "Skipped, cache in use";
    }

    image_cache::icon_cache_clear();
    image_cache::image_cache_clear();
    "Ok"
}

#[cfg(test)]
#[test]
fn cleanup_skips_an_active_spritesheet() {
    let reader = SPRITE_CACHE.read().unwrap();
    assert_eq!(cleanup(), "Skipped, cache in use");
    drop(reader);
    assert_eq!(cleanup(), "Ok");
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
    let _read = SPRITE_CACHE.read().unwrap_or_else(PoisonError::into_inner);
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
    let _write = SPRITE_CACHE.write().unwrap_or_else(PoisonError::into_inner);
    response(parallel::run(|| {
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

byond_fn!(fn iconforge_load_gags_config(config_path, config_json, config_icon_path) {
    let config_path = config_path.to_owned();
    let config_json = config_json.to_owned();
    let config_icon_path = config_icon_path.to_owned();
    Some(match catch_panic(|| gags::load_gags_config(&config_path, &config_json, &config_icon_path)) {
        Ok(o) => match o {
            Ok(o) => o,
            Err(e) => e.to_string()
        },
        Err(e) => e.to_string()
    })
});

byond_fn!(fn iconforge_load_gags_config_async(config_path, config_json, config_icon_path) {
    let config_path = config_path.to_owned();
    let config_json = config_json.to_owned();
    let config_icon_path = config_icon_path.to_owned();
    Some(jobs::start(move || {
        match catch_panic(|| gags::load_gags_config(&config_path, &config_json, &config_icon_path)) {
            Ok(o) => match o {
                Ok(o) => o,
                Err(e) => e.to_string()
            },
            Err(e) => e.to_string()
        }
    }))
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
