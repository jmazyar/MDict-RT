//! The `mdict://` protocol that serves definitions, About pages and dictionary files
//! to the entry frames.

use crate::audio;
use crate::library::Library;
use regex::{Captures, Regex};
use std::borrow::Cow;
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
        "aac" => "audio/aac",
        "opus" => "audio/ogg",
        "flac" => "audio/flac",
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

/// Dictionary scripts often open an entry with `location.href = "entry://word"`, which a web
/// view does not follow. Such assignments, and `location.assign()` and `location.replace()`,
/// go to the entry frame's `__mdictHref` and `__mdictGo` instead, which follow `entry://`,
/// `bword://` and `sound://` like a tapped link (entry-frame.html; web/backend.js does the same).
pub(crate) fn redirect_navigation(text: &str) -> Cow<'_, str> {
    static ASSIGN: OnceLock<Regex> = OnceLock::new();
    static CALL: OnceLock<Regex> = OnceLock::new();
    if !text.contains("location") {
        return Cow::Borrowed(text);
    }
    const TARGET: &str = r"(?m)(^|[^\w$.\-?&])(?:(?:window|self|document|top|parent)\s*\.\s*)?location";
    let assign = ASSIGN.get_or_init(|| Regex::new(&format!(r"{TARGET}(?:\s*\.\s*href)?\s*=([^=>])")).unwrap());
    let call = CALL.get_or_init(|| Regex::new(&format!(r"{TARGET}\s*\.\s*(?:assign|replace)\s*\(")).unwrap());
    // `var location = …` declares a variable of the script's own.
    let declared = |caps: &Captures| {
        let before = text[..caps.get(1).unwrap().end()].trim_end();
        ["var", "let", "const"].iter().any(|word| {
            before.strip_suffix(word).is_some_and(|rest| !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$'))
        })
    };
    let text = assign.replace_all(text, |caps: &Captures| {
        if declared(caps) { caps[0].to_string() } else { format!("{}__mdictHref={}", &caps[1], &caps[2]) }
    });
    if call.is_match(&text) {
        Cow::Owned(call.replace_all(&text, "${1}__mdictGo(").into_owned())
    } else {
        text
    }
}

/// `redirect_navigation` for an entry: only its scripts, `on…` attributes and `javascript:`
/// links change, so text that shows code reads as written.
fn redirect_entry_navigation(html: &str) -> Cow<'_, str> {
    static CODE: OnceLock<Regex> = OnceLock::new();
    if !html.contains("location") {
        return Cow::Borrowed(html);
    }
    let code = CODE.get_or_init(|| {
        Regex::new(r#"(?is)<script(?-u:\b)[^>]*>.*?</script\s*>|\son[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+)|\shref\s*=\s*(?:"\s*javascript:[^"]*"|'\s*javascript:[^']*')"#).unwrap()
    });
    code.replace_all(html, |found: &Captures| redirect_navigation(&found[0]).into_owned())
}

/// Removes what the entry's policy may not cover: tags that send the frame to another
/// address after a delay, and hints that make the web view contact a server ahead of time
/// (DNS prefetch, preconnect, prefetch, prerender). The web version drops all `meta` and such
/// `link` tags (web/backend.js `prepareEntry`).
fn remove_web_hints(html: &str) -> Cow<'_, str> {
    static HINTS: OnceLock<Regex> = OnceLock::new();
    let hints = HINTS.get_or_init(|| {
        // The hint has to be in the rel value itself, so a stylesheet named "prefetch.css"
        // or a data-rel attribute stays.
        Regex::new(concat!(
            r#"(?i)<meta(?-u:\b)[^>]*\shttp-equiv\s*=\s*["']?refresh[^>]*>"#,
            r#"|<link(?-u:\b)[^>]*\srel\s*=\s*(?:"[^"]*?HINT[^"]*"|'[^']*?HINT[^']*'|[^\s"'>]*?HINT[^\s"'>]*)[^>]*>"#,
        ).replace("HINT", "(?:dns-prefetch|preconnect|prefetch|prerender)").as_str()).unwrap()
    });
    hints.replace_all(html, "")
}

fn entry_document(html: &str) -> String {
    static ROOT_URL: OnceLock<regex::Regex> = OnceLock::new();
    static FILE_URL: OnceLock<regex::Regex> = OnceLock::new();
    // Keep root-relative and legacy file:// resource attributes inside the dictionary.
    let root_url = ROOT_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)((?-u:\b)(?:src|href)\s*=\s*["'])/([^/])"#).unwrap()
    });
    let file_url = FILE_URL.get_or_init(|| {
        regex::Regex::new(r#"(?i)([\s<](?:src|href|poster|background)\s*=\s*["']?)file:/+"#).unwrap()
    });
    let html = root_url.replace_all(html, "${1}${2}");
    let html = file_url.replace_all(&html, "${1}./");
    let html = remove_web_hints(&html);
    let html = redirect_entry_navigation(&html);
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
        if mime.starts_with("text/javascript") {
            if let Ok(script) = std::str::from_utf8(&bytes) {
                if let Cow::Owned(script) = redirect_navigation(script) {
                    return Some((script.into_bytes(), mime));
                }
            }
        }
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

#[cfg(test)]
mod tests {
    use super::redirect_navigation;

    #[test]
    fn removes_refresh_tags_and_server_hints() {
        assert_eq!(
            super::remove_web_hints(r#"<META HTTP-EQUIV="refresh" content="0;url=https://example.com"><link rel="dns-prefetch" href="//t.example.com"><link rel=preconnect href="https://t.example.com"><link rel="stylesheet" href="a.css"><link rel=stylesheet href=prefetch.css><link data-rel="prefetch" href="b.css"><p>a</p>"#),
            r#"<link rel="stylesheet" href="a.css"><link rel=stylesheet href=prefetch.css><link data-rel="prefetch" href="b.css"><p>a</p>"#
        );
    }

    #[test]
    fn scripts_open_entries_through_the_entry_frame() {
        assert_eq!(redirect_navigation("\t\twindow.location.href='entry://'+this.textContent;"),
            "\t\t__mdictHref='entry://'+this.textContent;");
        assert_eq!(redirect_navigation(r#"<a onclick="location.href = 'entry://try'">"#),
            r#"<a onclick="__mdictHref= 'entry://try'">"#);
        assert_eq!(redirect_navigation("document.location='bword://x';location.replace(u)"),
            "__mdictHref='bword://x';__mdictGo(u)");
        assert_eq!(
            super::redirect_entry_navigation(r#"<p>window.location = url</p><a onclick="location.href='entry://a'">a</a><script>location.href = "entry://b";</script>"#),
            r#"<p>window.location = url</p><a onclick="__mdictHref='entry://a'">a</a><script>__mdictHref= "entry://b";</script>"#);
        for unchanged in [
            "if (location.href == a) b()", "var location = 1", "let location=2", "f(location => 1)",
            "data.location = 3", "x.myLocation = 4", "location.hash = '#a'", "<a href=\"?location=x\">",
            "<div data-location=\"y\">", "no address here",
        ] {
            assert_eq!(redirect_navigation(unchanged), unchanged);
        }
    }
}
