use crate::{byond::GameThreadOnly, error::Result};
use noise::{NoiseFn, Perlin};
use std::collections::BTreeMap;

static GENERATORS: GameThreadOnly<BTreeMap<String, Perlin>> = GameThreadOnly::new(BTreeMap::new());

byond_fn!(fn noise_get_at_coordinates(seed, x, y) {
    get_at_coordinates(seed, x, y).ok()
});

//note that this will be 0 at integer x & y, scaling is left up to the caller
fn get_at_coordinates(seed_as_str: &str, x_as_str: &str, y_as_str: &str) -> Result<String> {
    let x = x_as_str.parse::<f64>()?;
    let y = y_as_str.parse::<f64>()?;
    // SAFETY: only `noise_get_at_coordinates` calls this, and BYOND only calls that from one thread.
    let generators = unsafe { GENERATORS.get_mut() };
    let generator = match generators.get(seed_as_str) {
        Some(generator) => generator,
        None => {
            let seed = seed_as_str.parse::<u32>()?;
            generators
                .entry(seed_as_str.to_owned())
                .or_insert(Perlin::new(seed))
        }
    };
    //perlin noise produces a result in [-sqrt(0.5), sqrt(0.5)] which we scale to [0, 1] for simplicity
    let unscaled = generator.get([x, y]);
    let scaled = (unscaled * 2.0_f64.sqrt() + 1.0) / 2.0;
    let clamped = scaled.clamp(0.0, 1.0);
    Ok(clamped.to_string())
}
