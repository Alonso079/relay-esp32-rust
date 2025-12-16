use std::{env, fs};
use std::path::PathBuf;

fn main() {
    // Considera "firmware" cualquier feature que empiece por FIRMWARE (bare metal)
    let is_firmware = env::vars().any(|(k, _)| k.starts_with("CARGO_FEATURE_FIRMWARE"));

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/");

    if !is_firmware {
        println!("cargo:warning=Compilación host: build.rs sin acciones (firmware deshabilitado)");
        return;
    }

    println!("cargo:rerun-if-changed=memory.x");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR no definido"));
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR no definido"));

    let memory_src = manifest_dir.join("memory.x");
    let memory_dst = out_dir.join("memory.x");

    if !memory_src.exists() {
        panic!(
            "No se encontró memory.x en {}. Copia el archivo de linker del ESP32 a la raíz del proyecto.",
            memory_src.display()
        );
    }

    fs::copy(&memory_src, &memory_dst)
        .unwrap_or_else(|err| panic!("No se pudo copiar memory.x a {}: {}", memory_dst.display(), err));

    println!("cargo:rustc-link-search={}", out_dir.display());
}
