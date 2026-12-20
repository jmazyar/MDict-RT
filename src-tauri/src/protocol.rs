//! The `mdict://` protocol that serves definitions, About pages and dictionary files
//! to the entry frames.

use crate::audio;
use crate::library::Library;
use std::sync::OnceLock;

pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| (b as char).to_digit(16);
            if let (Some(high), Some(low)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((high * 16 + low) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn mime_type(path: &str) -> &'static str {
    let extension = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match extension.as_str() {
        "css" => "text/css; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "html" | "htm" => "text/html; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" | "oga" => "audio/ogg",
        "m4a" => "audio/mp4",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}

/// What a sound file holds, whatever its name says: downloaded sounds can be an MP3 kept
/// under the name of the WAV file the dictionary asks for.
pub(crate) fn audio_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [b'I', b'D', b'3', ..] => Some("audio/mpeg"),
        [0xff, second, ..] if second & 0xf6 == 0xf0 => Some("audio/aac"),
        [0xff, second, ..] if second & 0xe0 == 0xe0 && second & 0x06 != 0 => Some("audio/mpeg"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'A', b'V', b'E', ..] => Some("audio/wav"),
        [b'O', b'g', b'g', b'S', ..] => Some("audio/ogg"),
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => Some("audio/mp4"),
        _ => None,
    }
}

// Dictionary scripts run in an opaque-origin frame, with access to local
// dictionary resources. Keep this policy separate from the app's own CSP.
const ENTRY_CSP: &str = "sandbox allow-scripts; default-src 'none'; \
    script-src 'unsafe-inline' mdict: http://mdict.localhost; \
    style-src 'unsafe-inline' mdict: http://mdict.localhost; \
    img-src data: blob: mdict: http://mdict.localhost; \
    font-src data: mdict: http://mdict.localhost; \
    media-src blob: data: mdict: http://mdict.localhost; \
    connect-src mdict: http://mdict.localhost; object-src 'none'; form-action 'none'; \
    base-uri mdict: http://mdict.localhost";

fn entry_document(html: &str) -> String {
    static ROOT_URL: OnceLock<regex::Regex> = OnceLock::new();
    static FILE_URL: OnceLock<regex::Regex> = OnceLock::new();
    // Keep root-relative and legacy file:// resource attributes inside the dictionary.
    let root_url = ROOT_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)(\b(?:src|href)\s*=\s*["'])/([^/])"#).unwrap()
    });
    let file_url = FILE_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)([\s<](?:src|href|poster|background)\s*=\s*["']?)file:/+"#).unwrap()
    });
    let html = root_url.replace_all(html, "${1}${2}");
    let html = file_url.replace_all(&html, "${1}./");
    format!(
        "{}{}{}",
        include_str!("entry-frame.html"),
        html,
        "</body></html>"
    )
}

/// Serves `mdict://localhost/<dictionary id>/<resource path>`: files next to
/// the `.mdx` file first, then resources stored in its `.mdd` files.
/// A query on the dictionary root serves a definition or About page.
pub(crate) fn serve_resource(
    library: Option<&Library>,
    uri_path: &str,
    query: Option<&str>,
) -> tauri::http::Response<Vec<u8>> {
    let decoded = percent_decode(uri_path.trim_start_matches('/'));
    let found = decoded.split_once('/').and_then(|(id, path)| {
        let id = id.parse::<usize>().ok()?;
        let library = library?;
        if path.is_empty() {
            let query = query?;
            if query == "icon" {
                let (name, bytes) = library.icon(id)?;
                return Some((bytes, mime_type(&name)));
            }
            let html = if query == "about" {
                library.about(id)?
            } else {
                let word = percent_decode(query.strip_prefix("entry=")?);
                library.definition(id, &word)?.html
            };
            return Some((
                entry_document(&html).into_bytes(),
                "text/html; charset=utf-8",
            ));
        }
        let bytes = library.resource(id, path)?;
        if audio::is_speex(path) {
            // Web views cannot play Speex, so convert it to WAV.
            return match audio::speex_to_wav(&bytes) {
                Ok(wav) => Some((wav, "audio/wav")),
                Err(e) => {
                    eprintln!("{path}: {e}");
                    None
                }
            };
        }
        let mime = match mime_type(path) {
            mime if mime.starts_with("audio/") => audio_type(&bytes).unwrap_or(mime),
            mime => mime,
        };
        Some((bytes, mime))
    });
    let builder = tauri::http::Response::builder()
        .header("Access-Control-Allow-Origin", "*")
        .header("Content-Security-Policy", ENTRY_CSP)
        .header("X-Content-Type-Options", "nosniff");
    match found {
        Some((bytes, mime)) => builder
            .status(200)
            .header("Content-Type", mime)
            .header(
                "Cache-Control",
                // Paths start with the dictionary's position, which another library reuses.
                "no-store",
            )
            .body(bytes),
        None => builder.status(404).body(Vec::new()),
    }
    .unwrap_or_default()
}
