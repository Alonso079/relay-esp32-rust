use std::env;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Considera "firmware" cualquier feature que empiece por FIRMWARE (bare metal)
    let is_firmware = env::vars().any(|(k, _)| k.starts_with("CARGO_FEATURE_FIRMWARE"));

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/");

    // Si NO es firmware puro, asume build con esp-idf (requiere ESP_IDF_PATH)
    if !is_firmware {
        use embuild::build::{CfgArgs, LinkArgs};
        CfgArgs::output_propagated("ESP_IDF")?;
        LinkArgs::output_propagated("ESP_IDF")?;
    }

    Ok(())
}
