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

    pub fn keys(&self) -> Result<String, String> {
        let keys: Vec<_> = self.0.keys.iter().map(|entry| &entry.text).collect();
        serde_json::to_string(&keys).map_err(|error| error.to_string())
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
