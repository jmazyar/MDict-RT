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
    word_list_code();
    build_date();
    if target == "macos" && env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86_64") {
        link_clang_runtime();
    }
    tauri_build::build()
}

/// A hash of the code and data that decide how headwords are read and packed, for the word
/// lists kept between starts (word_cache.rs): a list saved by different code is made again.
fn word_list_code() {
    let files = [
        "src/mdict.rs",
        "src/mdict/v3.rs",
        "src/search_key.rs",
        "src/headwords.rs",
        "src/word_cache.rs",
        "resources/traditional-simplified.txt",
        "Cargo.lock",
    ];
    // FNV-1a, the same on every build machine.
    let mut hash: u64 = 0xcbf29ce484222325;
    for file in files {
        println!("cargo:rerun-if-changed={file}");
        for byte in fs::read(file).unwrap_or_default() {
            hash = (hash ^ byte as u64).wrapping_mul(0x100000001b3);
        }
    }
    // Lowercasing comes from the Rust standard library, so its version counts too.
    let rustc = env::var("RUSTC").unwrap_or_else(|_| "rustc".into());
    let version = std::process::Command::new(rustc).arg("--version").output().map(|out| out.stdout).unwrap_or_default();
    for byte in version {
        hash = (hash ^ byte as u64).wrapping_mul(0x100000001b3);
    }
    println!("cargo:rustc-env=WORD_LIST_CODE={hash:016x}");
}

/// The day the app was built, shown in Settings › About: MDICT_BUILD_DATE (set by the release
/// workflow, YYYY-MM-DD) or else today, in UTC.
fn build_date() {
    println!("cargo:rerun-if-env-changed=MDICT_BUILD_DATE");
    let given = env::var("MDICT_BUILD_DATE").unwrap_or_default();
    let valid = given.len() == 10 && given.bytes().enumerate()
        .all(|(i, byte)| if i == 4 || i == 7 { byte == b'-' } else { byte.is_ascii_digit() });
    let date = if valid {
        given
    } else {
        let seconds = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs());
        // Days since 1970 to a calendar date (Howard Hinnant's civil_from_days).
        let z = (seconds / 86_400) as i64 + 719_468;
        let (era, day_of_era) = (z.div_euclid(146_097), z.rem_euclid(146_097));
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let shifted = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * shifted + 2) / 5 + 1;
        let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
        let year = year_of_era + era * 400 + i64::from(month <= 2);
        format!("{year:04}-{month:02}-{day:02}")
    };
    println!("cargo:rustc-env=BUILD_DATE={date}");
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
