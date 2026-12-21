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
    tauri_build::build()
}
