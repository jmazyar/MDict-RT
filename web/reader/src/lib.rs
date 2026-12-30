#![cfg(target_arch = "wasm32")]

#[path = "../../../src-tauri/src/audio.rs"]
mod audio;
mod browser_file;
#[path = "../../../src-tauri/src/mdict.rs"]
mod mdict;

use mdict::MdictFile;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
pub struct Archive(MdictFile);

#[wasm_bindgen]
impl Archive {
    #[wasm_bindgen(constructor)]
    pub fn new(file: web_sys::Blob, resource: bool) -> Result<Archive, String> {
        Ok(Self(MdictFile::open_blob(file, resource)?))
    }

    pub fn attribute(&self, name: &str) -> Option<String> {
        self.0.attribute(name).map(str::to_owned)
    }

    /// The headwords, separated by NUL (a key ends at NUL, so none contains one). They are
    /// handed over: records are read by offset, so the reader does not keep them, and the
    /// list is taken out and freed. Called once.
    pub fn keys(&mut self) -> String {
        let keys = std::mem::take(&mut self.0.keys);
        let mut joined = String::with_capacity(keys.iter().map(|entry| entry.text.len() + 1).sum());
        for (index, entry) in keys.into_iter().enumerate() {
            if index > 0 {
                joined.push('\0');
            }
            joined.push_str(&entry.text);
        }
        joined
    }

    pub fn text(&self, index: usize) -> Result<String, String> {
        self.0.record_text(index)
    }

    pub fn resource(&self, index: usize) -> Result<Vec<u8>, String> {
        self.0.record_bytes(index)
    }
}


#[wasm_bindgen(js_name = decodeSpeex)]
pub fn decode_speex(bytes: &[u8]) -> Result<Vec<u8>, String> {
    audio::speex_to_wav(bytes)
}
