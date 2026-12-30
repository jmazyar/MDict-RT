//! A dictionary's resources: its `.mdd` files, indexed by name, and its icon.

use crate::mdict::MdictFile;
#[cfg(desktop)]
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub(crate) const ICON_FORMATS: &[&str] = &["png", "ico", "svg", "webp", "jpg", "jpeg", "gif", "bmp"];

pub(crate) fn matching_icon(dictionary: &Path) -> Option<PathBuf> {
    let parent = dictionary.parent()?;
    let stem = dictionary.file_stem()?.to_str()?;
    let filename = dictionary.file_name()?.to_str()?;
    crate::files::children(parent).into_iter().filter_map(|(path, _)| {
        let icon_stem = path.file_stem()?.to_str()?;
        let extension = path.extension()?.to_str()?;
        let name_rank = if icon_stem.eq_ignore_ascii_case(stem) { 0 }
            else if icon_stem.eq_ignore_ascii_case(filename) { 1 }
            else { return None };
        let format_rank = ICON_FORMATS.iter().position(|format| extension.eq_ignore_ascii_case(format))?;
        crate::files::is_file(&path).then_some((name_rank, format_rank, path))
    }).min().map(|(_, _, path)| path)
}

pub(crate) fn icon_candidates(archive: &MdictFile, stem: &str) -> Vec<String> {
    static IMAGE_SOURCE: OnceLock<regex::Regex> = OnceLock::new();
    let sources = IMAGE_SOURCE.get_or_init(|| {
        regex::Regex::new(r#"(?i)<img(?-u:\b)[^>]*?\s+src\s*=\s*(?:"([^"]+)"|'([^']+)'|([^\s>"']+))"#)
            .unwrap()
    });
    let description = archive.attribute("Description").unwrap_or_default();
    let explicit = ["Icon", "Logo", "Cover"].into_iter().filter_map(|key| archive.attribute(key));
    let images = sources.captures_iter(description)
        .filter_map(|image| image.iter().skip(1).flatten().next().map(|value| value.as_str()));
    let mut paths: Vec<_> = explicit.chain(images).filter_map(|source| {
        let source = source.trim();
        if source.starts_with("//") || source.contains(':') {
            return None;
        }
        let decoded = crate::protocol::percent_decode(source).replace('\\', "/");
        let path = decoded.trim_start_matches('/').trim_start_matches("./");
        let extension = Path::new(path).extension()?.to_str()?;
        ICON_FORMATS.iter().any(|fmt| extension.eq_ignore_ascii_case(fmt)).then(|| path.to_string())
    }).collect();

    for prefix in ["", "images/", "img/"] {
        for name in [stem, "icon", "favicon", "logo", "cover"] {
            paths.extend(ICON_FORMATS.iter().map(|format| format!("{prefix}{name}.{format}")));
        }
    }
    paths
}

#[cfg(desktop)]
pub(crate) fn bundled_icon(archive: &MdictFile, candidates: &[String]) -> Option<(String, Vec<u8>)> {
    let mut ranks = HashMap::new();
    for (rank, path) in candidates.iter().enumerate() {
        ranks.entry(normalize_resource(path)).or_insert(rank);
    }
    let (index, key) = archive.keys.iter().enumerate()
        .filter_map(|(index, key)| ranks.get(&normalize_resource(&key.text)).map(|rank| (rank, index, key)))
        .min_by_key(|(rank, _, _)| *rank)
        .map(|(_, index, key)| (index, key))?;
    Some((key.text.replace('\\', "/"), archive.record_bytes(index).ok()?))
}

pub(super) fn normalize_resource(path: &str) -> String {
    let path = path.trim_start_matches(['/', '\\']);
    let mut out = String::with_capacity(path.len());
    for ch in path.chars() {
        if ch == '/' {
            out.push('\\');
        } else {
            out.extend(ch.to_lowercase());
        }
    }
    out
}

pub(super) struct Resources {
    pub(super) mdds: Vec<MdictFile>,
    /// The normalized resource paths, sorted, packed in one string (each ends at
    /// `name_ends`), with where each one is: (index into `mdds`, index into its keys). Packed
    /// like the headwords, as an `.mdd` can hold hundreds of thousands of names.
    names: String,
    name_ends: Vec<u32>,
    places: Vec<(u32, u32)>,
}

impl Resources {
    pub(super) fn load(paths: &[PathBuf]) -> Self {
        let mut mdds = Vec::new();
        for path in paths {
            match MdictFile::open(path, true) {
                Ok(mdd) => mdds.push(mdd),
                Err(e) => eprintln!("{}: {e}", path.display()),
            }
        }
        let mut found: Vec<(String, u32, u32)> = Vec::with_capacity(mdds.iter().map(|mdd| mdd.keys.len()).sum());
        for (m, mdd) in mdds.iter_mut().enumerate() {
            // Resources are found through `names` from here on, so the keys are freed.
            for (k, key) in mdd.take_keys().into_iter().enumerate() {
                found.push((normalize_resource(&key.text), m as u32, k as u32));
            }
        }
        // A name found twice is read from the first file and key that has it.
        found.sort_unstable();
        found.dedup_by(|later, first| later.0 == first.0);
        let mut resources = Self { mdds, names: String::new(), name_ends: Vec::new(), places: Vec::new() };
        for (name, m, k) in found {
            let Ok(end) = u32::try_from(resources.names.len() + name.len()) else { break };
            resources.names.push_str(&name);
            resources.name_ends.push(end);
            resources.places.push((m, k));
        }
        resources
    }

    /// Where the resource with this normalized path is: (index into `mdds`, index into its keys).
    pub(super) fn find(&self, name: &str) -> Option<(u32, u32)> {
        let at = |i: usize| {
            let start = if i == 0 { 0 } else { self.name_ends[i - 1] as usize };
            &self.names[start..self.name_ends[i] as usize]
        };
        let (mut low, mut high) = (0, self.name_ends.len());
        while low < high {
            let middle = low + (high - low) / 2;
            match at(middle).cmp(name) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return Some(self.places[middle]),
            }
        }
        None
    }
}
