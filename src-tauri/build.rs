use std::{env, fs, path::PathBuf};

fn main() {
    // The character table goes into the app compressed with brotli at its highest level, a
    // fraction of its 3.2 MB.
    // Phones have no Character Components tab, so they skip the slow compression.
    let table = "resources/dt.json";
    println!("cargo:rerun-if-changed={table}");
    let mut packed = Vec::new();
    let target = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target != "android" && target != "ios" {
        let data = fs::read(table).expect("read resources/dt.json");
        // A 4 MB window holds the whole table, and needs less memory to unpack than a larger one.
        let params = brotli::enc::BrotliEncoderParams { quality: 11, lgwin: 22, ..Default::default() };
        brotli::BrotliCompress(&mut data.as_slice(), &mut packed, &params).expect("compress the character table");
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("dt.json.br");
    fs::write(out, packed).expect("write the compressed character table");
    if target == "macos" && env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        link_clang_runtime();
    }
    tauri_build::build()
}

/// LAME (Make sounds smaller) asks which vector instructions an Intel Mac has with
/// `__builtin_cpu_supports`, which needs `___cpu_model` from clang's runtime library. Rust does
/// not link that library itself, so it is added here.
fn link_clang_runtime() {
    let compiler = env::var("CC").unwrap_or_else(|_| "cc".into());
    let output = std::process::Command::new(&compiler).arg("-print-resource-dir").output();
    let Some(resources) = output.ok().filter(|output| output.status.success())
        .and_then(|output| String::from_utf8(output.stdout).ok())
        .map(|dir| PathBuf::from(dir.trim()).join("lib").join("darwin"))
        .filter(|dir| dir.join("libclang_rt.osx.a").is_file())
    else {
        println!("cargo:warning=clang's runtime library was not found; linking LAME may fail");
        return;
    };
    println!("cargo:rustc-link-search=native={}", resources.display());
    println!("cargo:rustc-link-lib=static=clang_rt.osx");
}
