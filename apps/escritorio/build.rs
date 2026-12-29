use std::path::PathBuf;
use std::{env, fs};

use embed_manifest::{embed_manifest, new_manifest};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rustc-check-cfg=cfg(portatil)");
    let is_windows = env::var_os("CARGO_CFG_WINDOWS").is_some();
    if !is_windows || env::var_os("CARGO_FEATURE_PORTATIL").is_some() {
        println!("cargo:rustc-cfg=portatil");
    }
    if !is_windows {
        return;
    }
    // El manifiesto activa los controles modernos de Windows y el DPI por monitor.
    embed_manifest(new_manifest("SGD")).expect("no se pudo incrustar el manifiesto");
    embed_resource::compile("recursos/firma.rc", embed_resource::NONE)
        .manifest_required()
        .expect("no se pudo incrustar el icono");
    // Deja pdfium.dll junto al ejecutable.
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo define OUT_DIR"));
    let build = out.ancestors().find(|p| p.ends_with("build")).expect("OUT_DIR está dentro de build");
    let profile = build.parent().expect("build está dentro de la carpeta del perfil");
    fs::copy("vendor/pdfium.dll", profile.join("pdfium.dll")).expect("no se pudo copiar pdfium.dll");
    println!("cargo:rerun-if-changed=recursos");
    println!("cargo:rerun-if-changed=vendor/pdfium.dll");
}
