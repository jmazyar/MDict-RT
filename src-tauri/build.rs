use std::{env, fs, io::Write, path::PathBuf};

fn main() {
    // The character table goes into the app compressed: about 1.4 MB instead of 3.2 MB.
    let table = "resources/dt.json";
    println!("cargo:rerun-if-changed={table}");
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(&fs::read(table).expect("read resources/dt.json")).unwrap();
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("dt.json.z");
    fs::write(out, encoder.finish().unwrap()).expect("write the compressed character table");
    tauri_build::build()
}
