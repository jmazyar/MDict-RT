use std::{env, fs, path::PathBuf};

fn main() {
    // The character table goes into the app compressed with brotli at its highest level, a
    // fraction of its 3.2 MB.
    let table = "resources/dt.json";
    println!("cargo:rerun-if-changed={table}");
    let data = fs::read(table).expect("read resources/dt.json");
    let params = brotli::enc::BrotliEncoderParams { quality: 11, lgwin: 24, ..Default::default() };
    let mut packed = Vec::new();
    brotli::BrotliCompress(&mut data.as_slice(), &mut packed, &params).expect("compress the character table");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("dt.json.br");
    fs::write(out, packed).expect("write the compressed character table");
    tauri_build::build()
}
