//! A collection of MDict dictionaries loaded from a folder.

use crate::headwords::{Headwords, WordList};
use crate::mdict::MdictFile;
use crate::search_key::Folding;
use crate::word_cache;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// How deep sub-folders are searched for `.mdx` files.
pub(crate) const MAX_SCAN_DEPTH: usize = 6;
/// How many dictionaries are read at once.
#[cfg(any(target_os = "android", target_os = "ios"))]
const MAX_LOAD_THREADS: usize = 2;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const MAX_LOAD_THREADS: usize = 4;
/// How many `@@@LINK=` redirects are followed for one entry.
const MAX_REDIRECTS: usize = 5;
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

#[derive(Clone, Serialize)]
pub struct DictionaryInfo {
    pub id: usize,
    pub title: String,
    pub file: String,
    pub entries: usize,
    pub resource_files: usize,
}

#[derive(Clone, Serialize)]
pub struct LibraryInfo {
    pub dictionaries: Vec<DictionaryInfo>,
    pub errors: Vec<String>,
}

/// A dictionary that has the word looked up; its definition is asked for by the entry frame.
#[derive(Serialize)]
pub struct Match {
    pub dict_id: usize,
}

#[derive(Clone)]
pub struct Definition {
    pub dict_id: usize,
    pub html: String,
}

pub struct Dictionary {
    title: String,
    path: PathBuf,
    dir: PathBuf,
    mdx: MdictFile,
    /// The headwords, packed: the word index (in lowercase, sorted), and the headwords that
    /// Settings › Searching reads differently. Searches look in both.
    words: Headwords,
    /// What the saved word list must match, and whether it still has to be saved, when word
    /// lists are kept (word_cache.rs).
    stamp: Option<word_cache::Stamp>,
    unsaved: AtomicBool,
    mdd_paths: Vec<PathBuf>,
    /// Hidden in Settings: left out of lookups and the word index.
    hidden: AtomicBool,
    /// Read when first needed, so the headwords are ready without waiting for large `.mdd` files.
    resources: OnceLock<Resources>,
}

struct Resources {
    mdds: Vec<MdictFile>,
    /// The normalized resource paths, sorted, packed in one string (each ends at
    /// `name_ends`), with where each one is: (index into `mdds`, index into its keys). Packed
    /// like the headwords, as an `.mdd` can hold hundreds of thousands of names.
    names: String,
    name_ends: Vec<u32>,
    places: Vec<(u32, u32)>,
}

impl Resources {
    fn load(paths: &[PathBuf]) -> Self {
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
    fn find(&self, name: &str) -> Option<(u32, u32)> {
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

pub struct Library {
    folder: PathBuf,
    /// What searches ignore, from Settings › Searching, fixed when the library opens.
    folding: Folding,
    dictionaries: Vec<Dictionary>,
    errors: Vec<String>,
    /// The newest lookup's word and definitions, with the number it was started as: lookups
    /// run on several threads, so an older one can finish after a newer one.
    last_lookup: Mutex<(usize, String, Vec<Definition>)>,
    lookups: AtomicUsize,
}

/// The number after a headword, as in "bank (1)", "bank [2]", "bank 3" or "bank¹": up to three
/// digits, in brackets or not.
fn entry_number(rest: &str) -> Option<u32> {
    let rest = rest.trim();
    let rest = rest.strip_prefix(['(', '[']).unwrap_or(rest);
    let rest = rest.strip_suffix([')', ']']).unwrap_or(rest).trim();
    if rest.is_empty() || rest.chars().count() > 3 {
        return None;
    }
    rest.chars().try_fold(0, |number, ch| {
        let digit = match ch {
            '0'..='9' => ch as u32 - '0' as u32,
            '⁰' => 0,
            '¹' => 1,
            '²' => 2,
            '³' => 3,
            '\u{2074}'..='\u{2079}' => ch as u32 - 0x2070,
            _ => return None,
        };
        Some(number * 10 + digit)
    })
}

fn normalize_resource(path: &str) -> String {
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

impl Dictionary {
    fn load(path: &Path, folding: Folding) -> Result<Self, String> {
        let file = crate::files::open(path).map_err(|e| format!("cannot open file: {e}"))?;
        let stamp = word_cache::Stamp::of(path, &file, folding);
        // The word list saved last time when it still fits the file, else the file in full.
        let saved = stamp.as_ref().and_then(word_cache::load);
        let (mdx, words, unsaved) = match saved {
            Some(saved) => {
                match MdictFile::open_saved(path, file, &saved.table, saved.total_size, saved.offsets) {
                    Ok(mdx) => (mdx, saved.words, false),
                    Err(_) => {
                        let (mdx, words) = read_headwords(MdictFile::open(path, false)?, folding)?;
                        // A file the full read accepts but the saved list's checks do not, such
                        // as one cut short, is saved again only when the list really differs, so
                        // it is not written again at every start.
                        let same = mdx.record_table() == (saved.table, saved.total_size);
                        (mdx, words, !same)
                    }
                }
            }
            None => {
                let (mdx, words) = read_headwords(MdictFile::open_file(path, file, false)?, folding)?;
                (mdx, words, true)
            }
        };
        let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
        let stem = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();

        let title = mdx
            .attribute("Title")
            .map(str::trim)
            .filter(|t| !t.is_empty() && !t.contains("Title (No HTML code allowed)"))
            .map(str::to_string)
            .unwrap_or_else(|| stem.clone());

        let mdd_paths = find_resource_files(&dir, &stem);

        Ok(Self {
            title,
            path: path.to_path_buf(),
            dir,
            mdx,
            words,
            unsaved: AtomicBool::new(unsaved && stamp.is_some()),
            stamp,
            mdd_paths,
            hidden: AtomicBool::new(false),
            resources: OnceLock::new(),
        })
    }

    /// The entries for `word`: those spelled like it when there are any, else all that read the
    /// same with what Settings › Searching ignores, such as “Kamehameha the Great.” for
    /// "kamehameha the great". So in a dictionary with both "ma" and "má", each opens only its
    /// own entry. Then the word's numbered entries, such as "bank (1)" and "bank (2)".
    fn matching(&self, word: &str, folding: Folding) -> Vec<u32> {
        let plain = word.trim().to_lowercase();
        let key = folding.word(word);
        let index = self.words.index();
        let mut found: Vec<u32> = index.equal(&plain).iter().map(|(_, i)| i).collect();
        if found.is_empty() {
            found = index.equal(&key).iter().chain(self.words.folded().equal(&key).iter()).map(|(_, i)| i).collect();
        }
        let mut seen: HashSet<u32> = found.iter().copied().collect();
        // "bank (1)", "bank 1" or "bank¹": their keys follow the word's, as a space, a bracket
        // or a digit sorts before the letters, and superscript digits after them.
        let mut numbered: Vec<(u32, u32)> = Vec::new();
        let bases = if key == plain { vec![plain.as_str()] } else { vec![plain.as_str(), key.as_str()] };
        for base in bases {
            for (from, to) in [(' ', '`'), ('\u{b2}', '\u{207a}')] {
                let low = format!("{base}{from}");
                let high = format!("{base}{to}");
                let start = index.partition_point(|entry| entry < low.as_str());
                let end = index.partition_point(|entry| entry < high.as_str());
                for (entry, i) in index.slice(start, end.max(start)).iter() {
                    if let Some(number) = entry.get(base.len()..).and_then(entry_number) {
                        if seen.insert(i) {
                            numbered.push((number, i));
                        }
                    }
                }
            }
        }
        numbered.sort_unstable();
        found.extend(numbered.into_iter().map(|(_, i)| i));
        found
    }

    fn definitions(&self, word: &str, folding: Folding, depth: usize, seen: &mut HashSet<u32>) -> Vec<String> {
        let mut out = Vec::new();
        let indices = self.matching(word, folding);
        for index in indices {
            if !seen.insert(index) {
                continue;
            }
            let text = match self.mdx.record_text(index as usize) {
                Ok(text) => text,
                Err(e) => {
                    out.push(format!("<p><em>Could not read this entry: {}</em></p>", escape(&e)));
                    continue;
                }
            };
            match text.trim_start().strip_prefix("@@@LINK=") {
                Some(target) if depth < MAX_REDIRECTS => {
                    let target = target.lines().next().unwrap_or("").trim();
                    out.extend(self.definitions(target, folding, depth + 1, seen));
                }
                Some(_) => {}
                None => out.push(text),
            }
        }
        out
    }

    fn resource(&self, relative: &str) -> Option<Vec<u8>> {
        let relative = relative.replace('\\', "/");
        let relative = relative.trim_start_matches('/');
        if let Some(bytes) = self
            .local_resource(relative)
            .or_else(|| self.versioned_stylesheet(relative))
            .and_then(|path| crate::files::read(&path).ok())
        {
            return Some(bytes);
        }

        let resources = self.resources();
        let (mdd, key) = resources.find(&normalize_resource(relative))?;
        resources.mdds[mdd as usize].record_bytes(key as usize).ok()
    }

    fn resources(&self) -> &Resources {
        self.resources.get_or_init(|| Resources::load(&self.mdd_paths))
    }

    fn local_resource(&self, relative: &str) -> Option<PathBuf> {
        let path = Path::new(relative);
        if relative.is_empty() || !path.components().all(|part| matches!(part, Component::Normal(_))) {
            return None;
        }
        // Dictionary files are read through the reader, never sent whole to a page.
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mdx") || ext.eq_ignore_ascii_case("mdd")) {
            return None;
        }
        let path = self.dir.join(path);
        crate::files::is_file(&path).then_some(path)
    }

    fn versioned_stylesheet(&self, relative: &str) -> Option<PathBuf> {
        let requested = Path::new(relative);
        if relative.contains('/') || !requested.extension()?.eq_ignore_ascii_case("css") {
            return None;
        }
        let requested_stem = requested.file_stem()?.to_str()?.to_lowercase();
        let dictionary_stem = self.path.file_stem()?.to_str()?.to_lowercase();
        // For example, an entry can link to sample.css while its dictionary
        // ships the stylesheet as Sample.2024.css.
        if dictionary_stem != requested_stem
            && !dictionary_stem
                .strip_prefix(&requested_stem)
                .is_some_and(|suffix| suffix.starts_with('.'))
        {
            return None;
        }
        let stylesheet = self.path.with_extension("css");
        crate::files::is_file(&stylesheet).then_some(stylesheet)
    }

    fn icon(&self) -> Option<String> {
        let stem = self.path.file_stem()?.to_str()?;
        if let Some(icon) = matching_icon(&self.path) {
            return Some(icon.file_name()?.to_str()?.into());
        }
        icon_candidates(&self.mdx, stem).into_iter().find(|path| {
            self.local_resource(path).is_some() || self.resources().find(&normalize_resource(path)).is_some()
        })
    }

}

/// Packs the headwords of an `.mdx` file read in full, and frees its keys.
fn read_headwords(mut mdx: MdictFile, folding: Folding) -> Result<(MdictFile, Headwords), String> {
    let keys = mdx.take_keys();
    let words = Headwords::build(keys.iter().map(|key| key.text.as_str()), folding)?;
    Ok((mdx, words))
}

/// Finds `<stem>.mdd`, `<stem>.1.mdd`, `<stem>.2.mdd`, ... next to an `.mdx` file.
pub(crate) fn find_resource_files(dir: &Path, stem: &str) -> Vec<PathBuf> {
    let stem = stem.to_lowercase();
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    for (path, is_dir) in crate::files::children(dir) {
        if is_dir {
            continue;
        }
        let Some(name) = path.file_name().map(|name| name.to_string_lossy().to_lowercase()) else { continue };
        let Some(base) = name.strip_suffix(".mdd") else { continue };
        let order = if base == stem {
            Some(0)
        } else {
            base.strip_prefix(&stem)
                .and_then(|suffix| suffix.strip_prefix('.'))
                .and_then(|number| number.parse::<u32>().ok())
                .map(|number| number.saturating_add(1))
        };
        if let Some(order) = order {
            if crate::files::is_file(&path) {
                found.push((order, path));
            }
        }
    }
    found.sort();
    found.into_iter().map(|(_, path)| path).collect()
}

pub(crate) fn find_dictionary_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    for (path, is_dir) in crate::files::children(dir) {
        if is_dir {
            if depth < MAX_SCAN_DEPTH {
                find_dictionary_files(&path, depth + 1, out);
            }
        } else if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mdx"))
        {
            out.push(path);
        }
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Library {
    pub fn load(folder: &Path, folding: Folding) -> Result<Self, String> {
        if !crate::files::is_dir(folder) {
            return Err(format!("Folder not found: {}", folder.display()));
        }
        let mut files = Vec::new();
        find_dictionary_files(folder, 0, &mut files);
        files.sort();
        Ok(Self::load_dictionaries(folder, &files, folding))
    }

    /// Loads individual `.mdx` files. Their `.mdd` and sidecar files are found beside them.
    #[cfg(desktop)]
    pub fn load_files(mut files: Vec<PathBuf>, folding: Folding) -> Result<Self, String> {
        files.sort();
        files.dedup();
        let library = Self::load_dictionaries(Path::new(""), &files, folding);
        if library.dictionaries.is_empty() {
            return Err(format!("No readable dictionaries in the selected files. {}", library.errors.join("\n")));
        }
        Ok(library)
    }

    fn load_dictionaries(folder: &Path, files: &[PathBuf], folding: Folding) -> Self {
        // Each thread takes the next file as soon as it is done, so one large dictionary does
        // not hold up the others.
        // A few at a time: each one holds its compressed headwords while it reads them, so
        // reading many large files at once can use a lot of memory, above all on a phone.
        let threads = std::thread::available_parallelism().map_or(2, |n| n.get())
            .min(MAX_LOAD_THREADS)
            .min(files.len());
        let next = AtomicUsize::new(0);
        let slots: Vec<Mutex<Option<Result<Dictionary, String>>>> =
            files.iter().map(|_| Mutex::new(None)).collect();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(at) else { break };
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Dictionary::load(path, folding)))
                        .unwrap_or_else(|_| Err("unexpected error while reading".into()));
                    *slots[at].lock().unwrap_or_else(|e| e.into_inner()) = Some(result);
                });
            }
        });
        let results = files.iter().zip(slots).map(|(path, slot)| {
            let result = slot.into_inner().unwrap_or_else(|e| e.into_inner());
            (path, result.unwrap_or_else(|| Err("unexpected error while reading".into())))
        });

        let mut dictionaries = Vec::new();
        let mut errors = Vec::new();
        for (path, result) in results {
            match result {
                Ok(dictionary) => {
                    dictionaries.push(dictionary);
                }
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }

        Self {
            folder: folder.to_path_buf(),
            folding,
            dictionaries,
            errors,
            last_lookup: Mutex::default(),
            lookups: AtomicUsize::new(0),
        }
    }

    /// Saves the word lists of the dictionaries read in full (word_cache.rs), while `current()`
    /// holds, so the next start reads them quickly. Run in the background after loading.
    pub fn save_word_lists(&self, current: impl Fn() -> bool) {
        for dictionary in &self.dictionaries {
            if !current() {
                return;
            }
            if dictionary.unsaved.swap(false, Ordering::Relaxed) {
                if let Some(stamp) = &dictionary.stamp {
                    word_cache::save(stamp, &dictionary.mdx, &dictionary.words);
                }
            }
        }
        word_cache::prune();
    }

    /// Reads the `.mdd` files of the shown dictionaries in the background after loading, while
    /// `current()` holds, so the first definitions with pictures or sounds do not wait for them.
    /// Hidden ones are read when first needed.
    pub fn prepare_resources(&self, current: impl Fn() -> bool) {
        for dictionary in &self.dictionaries {
            if !current() {
                return;
            }
            if !dictionary.hidden.load(Ordering::Relaxed) {
                dictionary.resources();
            }
        }
    }

    /// The dictionary's icon, for its About page: a picture beside it or in its `.mdd`.
    pub fn icon(&self, dict_id: usize) -> Option<(String, Vec<u8>)> {
        let dictionary = self.dictionaries.get(dict_id)?;
        let name = dictionary.icon()?;
        let bytes = dictionary.resource(&name)?;
        Some((name, bytes))
    }

    /// Hides the dictionaries with these ids, and shows the others.
    pub fn set_hidden(&self, ids: &[usize]) {
        for (id, dictionary) in self.dictionaries.iter().enumerate() {
            dictionary.hidden.store(ids.contains(&id), Ordering::Relaxed);
        }
    }

    /// Hides the dictionaries with these files, as listed in `info`.
    pub fn hide_files(&self, files: &[String]) {
        for dictionary in &self.dictionaries {
            let file = self.relative_file(dictionary);
            dictionary.hidden.store(files.iter().any(|hidden| *hidden == file), Ordering::Relaxed);
        }
    }

    /// The dictionary's path relative to the opened folder, or its full path.
    fn relative_file(&self, dictionary: &Dictionary) -> String {
        dictionary.path.strip_prefix(&self.folder).unwrap_or(&dictionary.path).to_string_lossy().into_owned()
    }

    pub fn info(&self) -> LibraryInfo {
        LibraryInfo {
            dictionaries: self
                .dictionaries
                .iter()
                .enumerate()
                .map(|(id, d)| DictionaryInfo {
                    id,
                    title: d.title.clone(),
                    file: self.relative_file(d),
                    entries: d.words.len(),
                    resource_files: d.mdd_paths.len(),
                })
                .collect(),
            errors: self.errors.clone(),
        }
    }

    /// The dictionaries a word index search covers: all of them, or only the one with the
    /// given id.
    fn searched(&self, dictionary: Option<usize>) -> impl Iterator<Item = &Dictionary> + '_ {
        self.dictionaries
            .iter()
            .enumerate()
            .filter(move |(id, d)| dictionary.map_or(!d.hidden.load(Ordering::Relaxed), |only| only == *id))
            .map(|(_, d)| d)
    }

    /// Headwords starting with `prefix`, merged across the searched dictionaries. With
    /// `anywhere`, headwords that contain it elsewhere follow. An empty prefix browses from
    /// the beginning of the index.
    pub fn suggest(&self, prefix: &str, limit: usize, dictionary: Option<usize>, anywhere: bool) -> Vec<String> {
        let plain = prefix.to_lowercase();
        let key = self.folding.prefix(prefix);
        if plain.trim().is_empty() {
            return self.browse_from_start(limit, dictionary);
        }
        // Sorted as Settings › Searching reads them, so "“Kamehameha" is among the words
        // starting with k; then by the headword itself.
        let mut merged: BTreeMap<(String, String), &str> = BTreeMap::new();
        for dictionary in self.searched(dictionary) {
            let words = &dictionary.words;
            let mut lists = vec![words.index().starting(&plain)];
            if key != plain {
                lists.push(words.index().starting(&key));
            }
            lists.push(words.folded().starting(&key));
            for list in lists {
                let mut taken = 0;
                for (_, i) in list.iter() {
                    if taken >= limit {
                        break;
                    }
                    let text = words.written(i);
                    let sort = (self.folding.word(text), text.to_lowercase());
                    if !text.is_empty() && !merged.contains_key(&sort) {
                        merged.insert(sort, text);
                        taken += 1;
                    }
                }
            }
        }
        let mut words: Vec<String> = merged.into_values().take(limit).map(str::to_string).collect();
        if anywhere && words.len() < limit && key.trim().chars().count() >= 2 {
            let shown: HashSet<String> = words.iter().map(|word| word.to_lowercase()).collect();
            for word in self.containing(&plain, &key, limit - words.len(), dictionary) {
                if words.len() >= limit {
                    break;
                }
                if !shown.contains(&word.to_lowercase()) {
                    words.push(word);
                }
            }
        }
        words
    }

    /// Up to `limit` headwords that contain `plain` (or, read as the settings read it, `key`)
    /// after their start, in index order.
    fn containing(&self, plain: &str, key: &str, limit: usize, dictionary: Option<usize>) -> Vec<String> {
        let plain = plain.trim();
        let key = key.trim();
        // Only the smallest keys are kept while the lists are read; a headword can be found
        // through both lists, so a few more are kept.
        let keep = limit * 2;
        let mut found: BTreeMap<&str, &str> = BTreeMap::new();
        for dictionary in self.searched(dictionary) {
            let words = &dictionary.words;
            let mut lists = vec![(words.index(), plain)];
            if key != plain {
                lists.push((words.index(), key));
            }
            lists.push((words.folded(), key));
            for (list, part) in lists {
                for (entry, i) in list.iter() {
                    // The list is sorted, so once enough smaller keys are kept, nothing after
                    // this one in it can be.
                    if found.len() >= keep && found.last_key_value().is_some_and(|(last, _)| *last <= entry) {
                        break;
                    }
                    if entry.starts_with(part) || !entry.contains(part) {
                        continue;
                    }
                    // The first spelling found is kept, as in `suggest`.
                    found.entry(entry).or_insert(words.written(i));
                    if found.len() > keep {
                        found.pop_last();
                    }
                }
            }
        }
        let mut seen = HashSet::new();
        found
            .into_values()
            .filter(|text| !text.is_empty() && seen.insert(text.to_lowercase()))
            .take(limit)
            .map(str::to_string)
            .collect()
    }

    fn browse_from_start(&self, limit: usize, dictionary: Option<usize>) -> Vec<String> {
        let mut merged: BTreeMap<&str, &str> = BTreeMap::new();
        for dictionary in self.searched(dictionary) {
            let mut taken = 0;
            for (key, i) in dictionary.words.index().iter() {
                if taken >= limit {
                    break;
                }
                if !key.is_empty() && !merged.contains_key(key) {
                    merged.insert(key, dictionary.words.written(i));
                    taken += 1;
                }
            }
        }
        merged.into_values().take(limit).map(str::to_string).collect()
    }

    /// Up to `limit` headwords next to `from` in the merged index, in index order: the ones
    /// after it, or with `forward` false the ones before it. Used to scroll the word index,
    /// which lists the headwords as they are written, whatever the search settings.
    pub fn browse(&self, from: &str, forward: bool, limit: usize, dictionary: Option<usize>) -> Vec<String> {
        let from = from.trim().to_lowercase();
        let mut merged: BTreeMap<&str, &str> = BTreeMap::new();
        for dictionary in self.searched(dictionary) {
            let index = dictionary.words.index();
            let words: Box<dyn Iterator<Item = (&str, u32)> + '_> = if forward {
                Box::new(index.slice(index.partition_point(|key| key <= from.as_str()), index.len()).iter())
            } else {
                Box::new(index.slice(0, index.partition_point(|key| key < from.as_str())).iter().rev())
            };
            let mut taken = 0;
            for (key, i) in words {
                if taken >= limit {
                    break;
                }
                if !key.is_empty() && !merged.contains_key(key) {
                    merged.insert(key, dictionary.words.written(i));
                    taken += 1;
                }
            }
        }
        let words = merged.into_values().map(str::to_string);
        if forward {
            words.take(limit).collect()
        } else {
            let mut words: Vec<_> = words.rev().take(limit).collect();
            words.reverse();
            words
        }
    }

    /// The groups of the word index under `prefix`: one for each character that follows it,
    /// such as "ab", "ac", … under "a", with the number of different headwords in each.
    /// A headword equal to `prefix` is its own group, named `prefix`. Made from the headwords
    /// as they are written: “Kamehameha the Great.” is under “, which the page shows in #.
    pub fn groups(&self, prefix: &str, dictionary: Option<usize>) -> Vec<(String, usize)> {
        let prefix = prefix.to_lowercase();
        let ranges: Vec<WordList<'_>> = self.searched(dictionary).map(|d| d.words.index().starting(&prefix)).collect();
        // Merges the dictionaries' sorted ranges, smallest key first, counting each headword once.
        let mut next = vec![0usize; ranges.len()];
        let mut heap: BinaryHeap<Reverse<(&str, usize)>> = ranges
            .iter()
            .enumerate()
            .filter_map(|(at, range)| range.first().map(|(key, _)| Reverse((key, at))))
            .collect();
        let mut groups: Vec<(String, usize)> = Vec::new();
        let mut previous: Option<&str> = None;
        while let Some(Reverse((key, at))) = heap.pop() {
            next[at] += 1;
            if let Some((following, _)) = ranges[at].get(next[at]) {
                heap.push(Reverse((following, at)));
            }
            if key.is_empty() || previous == Some(key) {
                continue;
            }
            previous = Some(key);
            let group = match key[prefix.len()..].chars().next() {
                Some(ch) => &key[..prefix.len() + ch.len_utf8()],
                None => key,
            };
            match groups.last_mut() {
                Some((last, count)) if last.as_str() == group => *count += 1,
                _ => groups.push((group.to_string(), 1)),
            }
        }
        groups
    }

    /// Words spelled like `word`, for a word with no entry. A suggestion differs by at most
    /// two missing, extra, or wrong letters or swapped neighbours (one for short words),
    /// compared as Settings › Searching reads them. Closer spellings come first, then words
    /// found in more dictionaries.
    pub fn similar(&self, word: &str, limit: usize) -> Vec<String> {
        let query: Vec<char> = self.folding.word(word).chars().collect();
        if query.is_empty() || query.len() > 48 {
            return Vec::new();
        }
        let max = if query.len() <= 4 { 1 } else { 2 };
        let mut distance = SpellingDistance::default();
        // By headword: (edits, number of dictionaries, headword as written).
        let mut found: HashMap<String, (usize, usize, &str)> = HashMap::new();
        for dictionary in self.searched(None) {
            let mut here: HashMap<String, (usize, &str)> = HashMap::new();
            // Headwords the settings read differently are compared in that form only.
            let words = &dictionary.words;
            let mut read_differently = vec![false; words.len()];
            for (key, i) in words.folded().iter() {
                read_differently[i as usize] = true;
                if let Some(edits) = distance.within(&query, key, max).filter(|&edits| edits > 0) {
                    let text = words.written(i);
                    here.entry(text.to_lowercase()).or_insert((edits, text));
                }
            }
            let mut previous: Option<&str> = None;
            for (key, i) in words.index().iter() {
                if previous == Some(key) || read_differently[i as usize] {
                    continue;
                }
                previous = Some(key);
                if let Some(edits) = distance.within(&query, key, max).filter(|&edits| edits > 0) {
                    here.entry(key.to_string()).or_insert((edits, words.written(i)));
                }
            }
            for (key, (edits, text)) in here {
                found.entry(key).or_insert((edits, 0, text)).1 += 1;
            }
        }
        let mut words: Vec<_> = found.into_iter().collect();
        words.sort_by(|(a_key, (a_edits, a_count, _)), (b_key, (b_edits, b_count, _))| {
            let other_start = |key: &str| key.chars().next() != query.first().copied();
            a_edits
                .cmp(b_edits)
                .then(b_count.cmp(a_count))
                .then(other_start(a_key).cmp(&other_start(b_key)))
                .then(a_key.cmp(b_key))
        });
        words.into_iter().take(limit).map(|(_, (_, _, text))| text.to_string()).collect()
    }

    /// Definitions of `word` from every dictionary that contains it. They are kept until the
    /// next lookup, because each entry frame then asks for its own definition again. The app
    /// uses `lookup_with`; this is for the tests.
    #[cfg(test)]
    pub fn lookup(&self, word: &str) -> Vec<Match> {
        self.lookup_with(word, &[])
    }

    /// Like `lookup`, with the entries of `also` after the word's own in each dictionary, such
    /// as the English base forms the page found ("run" for "running"). A dictionary that has
    /// only those counts too.
    pub fn lookup_with(&self, word: &str, also: &[String]) -> Vec<Match> {
        let started = self.lookups.fetch_add(1, Ordering::Relaxed) + 1;
        let found: Vec<Definition> = (0..self.dictionaries.len())
            .filter(|&id| !self.dictionaries[id].hidden.load(Ordering::Relaxed))
            .filter_map(|id| self.read_definition(id, word, also))
            .collect();
        let matches = found.iter().map(|definition| Match { dict_id: definition.dict_id }).collect();
        let mut last = self.last_lookup.lock().unwrap_or_else(|e| e.into_inner());
        if started > last.0 {
            *last = (started, word.to_string(), found);
        }
        matches
    }

    pub fn definition(&self, id: usize, word: &str) -> Option<Definition> {
        {
            let last = self.last_lookup.lock().unwrap_or_else(|e| e.into_inner());
            if last.1 == word {
                if let Some(found) = last.2.iter().find(|definition| definition.dict_id == id) {
                    return Some(found.clone());
                }
            }
        }
        self.read_definition(id, word, &[])
    }

    fn read_definition(&self, id: usize, word: &str, also: &[String]) -> Option<Definition> {
        let dictionary = self.dictionaries.get(id)?;
        // One set for all the words, so an entry reached from two of them is shown once.
        let mut seen = HashSet::new();
        let mut entries = dictionary.definitions(word, self.folding, 0, &mut seen);
        for other in also {
            entries.extend(dictionary.definitions(other, self.folding, 0, &mut seen));
        }
        (!entries.is_empty()).then(|| Definition {
            dict_id: id,
            html: entries.join("<hr class=\"dt-entry-separator\">"),
        })
    }

    pub fn resource(&self, dict_id: usize, path: &str) -> Option<Vec<u8>> {
        self.dictionaries.get(dict_id)?.resource(path)
    }

    pub fn about(&self, dict_id: usize) -> Option<String> {
        let dictionary = self.dictionaries.get(dict_id)?;
        let description = dictionary.mdx.attribute("Description").unwrap_or("").trim();
        if !description.is_empty() {
            return Some(description.into());
        }

        Some(format!(
            "<p>{} entries · {} resource files</p><p>No description is included with this dictionary.</p>",
            dictionary.words.len(),
            dictionary.mdd_paths.len()
        ))
    }
}

/// Counts the edits between two spellings, reusing its rows between words.
#[derive(Default)]
struct SpellingDistance {
    word: Vec<char>,
    before: Vec<usize>,
    previous: Vec<usize>,
    row: Vec<usize>,
}

impl SpellingDistance {
    /// Insertions, deletions, substitutions, and swaps of neighbouring letters needed to turn
    /// `query` into `key`, or `None` when more than `max` are needed.
    fn within(&mut self, query: &[char], key: &str, max: usize) -> Option<usize> {
        // Each character takes at least one byte and at most four.
        if key.len() + max < query.len() || key.len() > (query.len() + max) * 4 {
            return None;
        }
        self.word.clear();
        self.word.extend(key.chars());
        let (a, b) = (query, &self.word);
        if a.len().abs_diff(b.len()) > max {
            return None;
        }
        let n = b.len();
        self.before.clear();
        self.before.resize(n + 1, 0);
        self.previous.clear();
        self.previous.extend(0..=n);
        self.row.clear();
        self.row.resize(n + 1, 0);
        for i in 1..=a.len() {
            self.row[0] = i;
            let mut best = i;
            for j in 1..=n {
                let cost = usize::from(a[i - 1] != b[j - 1]);
                let mut edits = (self.previous[j] + 1)
                    .min(self.row[j - 1] + 1)
                    .min(self.previous[j - 1] + cost);
                if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                    edits = edits.min(self.before[j - 2] + 1);
                }
                self.row[j] = edits;
                best = best.min(edits);
            }
            if best > max {
                return None;
            }
            std::mem::swap(&mut self.before, &mut self.previous);
            std::mem::swap(&mut self.previous, &mut self.row);
        }
        (self.previous[n] <= max).then_some(self.previous[n])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mdict::test_writer::{build, Options};

    #[test]
    fn merges_the_word_index_of_several_dictionaries() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-groups-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (title, words) in [("First", ["ap pie", "apple", "apricot", "banana"]), ("Second", ["Apple", "avocado", "cherry", "date"])] {
            let options = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title };
            let entries: Vec<(&str, &[u8])> = words.iter().map(|word| (*word, &b"<p>x</p>"[..])).collect();
            std::fs::write(dir.join(format!("{title}.mdx")), build(&entries, &options)).unwrap();
        }
        let library = Library::load(&dir, Folding::default()).unwrap();
        let second = library.info().dictionaries.iter().find(|d| d.title == "Second").unwrap().id;
        let group = |prefix: &str, count: usize| (prefix.to_string(), count);
        // "apple" is in both dictionaries and is counted once.
        assert_eq!(library.groups("", None), vec![group("a", 4), group("b", 1), group("c", 1), group("d", 1)]);
        assert_eq!(library.groups("a", None), vec![group("ap", 3), group("av", 1)]);
        assert_eq!(library.groups("a", Some(second)), vec![group("ap", 1), group("av", 1)]);
        assert_eq!(library.suggest("a", 10, None, false).len(), 4);
        // A group can end in a space: "ap " holds "ap pie", not "apple".
        assert_eq!(library.groups("ap", None), vec![group("ap ", 1), group("app", 1), group("apr", 1)]);
        assert_eq!(library.groups("ap ", None), vec![group("ap p", 1)]);
        assert_eq!(library.suggest("ap ", 10, None, false), vec!["ap pie"]);
        assert_eq!(library.browse("apricot", true, 10, Some(second)), vec!["avocado", "cherry", "date"]);
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ignores_punctuation_accents_and_chinese_script() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-folding-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let options = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title: "Words" };
        let entries: [(&str, &[u8]); 9] = [
            ("“Kamehameha the Great.”", b"<p>king</p>"),
            ("bank (2)", b"<p>money</p>"),
            ("bank (1)", b"<p>river</p>"),
            ("run", b"<p>to run</p>"),
            ("café", b"<p>with accent</p>"),
            ("cafe", b"<p>no accent</p>"),
            ("ma", b"<p>ma plain</p>"),
            ("má", b"<p>ma rising</p>"),
            ("漢字", b"<p>hanzi</p>"),
        ];
        std::fs::write(dir.join("Words.mdx"), build(&entries, &options)).unwrap();
        let all = Folding { punctuation: true, accents: true, chinese: true };
        let library = Library::load(&dir, all).unwrap();
        let html = |word: &str| {
            assert_eq!(library.lookup(word).len(), 1, "{word}");
            library.definition(0, word).unwrap().html
        };
        assert_eq!(library.suggest("Kameha", 10, None, false), ["“Kamehameha the Great.”"]);
        assert_eq!(library.suggest("cafe", 10, None, false), ["cafe", "café"]);
        assert!(html("Kamehameha the Great").contains("king"));
        // An exact spelling opens only its own entry.
        assert!(html("cafe").contains("no accent") && !html("cafe").contains("with accent"));
        assert!(html("CAFÉ").contains("with accent") && !html("CAFÉ").contains("no accent"));
        assert!(html("ma").contains("ma plain") && !html("ma").contains("rising"));
        assert!(html("mà").contains("ma plain") && html("mà").contains("ma rising"));
        assert!(html("汉字").contains("hanzi"));
        let group = |prefix: &str, count: usize| (prefix.to_string(), count);
        // The word index lists the headwords as they are written.
        assert_eq!(library.groups("", None), vec![group("b", 2), group("c", 2), group("m", 2), group("r", 1), group("“", 1), group("漢", 1)]);
        assert_eq!(library.browse("cafe", true, 10, None), ["café", "ma", "má", "run", "“Kamehameha the Great.”", "漢字"]);
        assert_eq!(library.suggest("“Kame", 10, None, false), ["“Kamehameha the Great.”"]);
        // Anywhere in the headword, after the ones that start with it.
        assert!(library.suggest("great", 10, None, false).is_empty());
        assert_eq!(library.suggest("great", 10, None, true), ["“Kamehameha the Great.”"]);
        assert_eq!(library.suggest("a", 10, None, true), Vec::<String>::new());
        // Numbered entries are all shown, in the order of their numbers.
        let bank = html("bank");
        assert!(bank.find("river").unwrap() < bank.find("money").unwrap());
        assert_eq!(super::entry_number(" (12)"), Some(12));
        assert_eq!(super::entry_number("²"), Some(2));
        assert_eq!(super::entry_number(" account"), None);
        // Other words, such as English base forms, follow the word's own entries.
        assert!(library.lookup("running").is_empty());
        assert_eq!(library.lookup_with("running", &["runn".into(), "run".into()]).len(), 1);
        assert!(library.definition(0, "running").unwrap().html.contains("to run"));
        assert_eq!(library.similar("cafee", 8), ["cafe", "café"]);

        // With the options off, words are compared as they are written.
        let library = Library::load(&dir, Folding::default()).unwrap();
        assert!(library.suggest("Kameha", 10, None, false).is_empty());
        assert!(library.lookup("汉字").is_empty());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn looks_up_words_and_resources() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-lib-{}", std::process::id()));
        let sub = dir.join("nested");
        std::fs::create_dir_all(&sub).unwrap();

        let mdx = Options { v2: true, utf16: false, encrypt_index: true, compression: 2, title: "Fruits" };
        let entries: [(&str, &[u8]); 4] = [
            ("Apple", b"<p>A fruit <img src=\"/img/a.png\"><script src=\"/toggle.js\"></script></p>"),
            ("apples", b"@@@LINK=Apple\r\n"),
            ("Banana", b"<p>Yellow <img src=file://img/a.png></p>"),
            ("cherry", b"<p>Red</p>"),
        ];
        std::fs::write(sub.join("Fruits.2020.mdx"), build(&entries, &mdx)).unwrap();
        let mdd = Options { v2: true, utf16: true, encrypt_index: false, compression: 2, title: "" };
        let resources: [(&str, &[u8]); 3] = [
            ("\\img\\a.png", b"PNG"),
            ("\\x.css", b"MDD-CSS"),
            ("\\icon.png", b"MDD-ICON"),
        ];
        std::fs::write(sub.join("Fruits.2020.mdd"), build(&resources, &mdd)).unwrap();
        std::fs::write(sub.join("x.css"), b"FILE-CSS").unwrap();

        let library = Library::load(&dir, Folding::default()).unwrap();
        let info = library.info();
        assert!(info.errors.is_empty(), "{:?}", info.errors);
        assert_eq!(info.dictionaries.len(), 1);
        assert_eq!(info.dictionaries[0].title, "Fruits");
        assert_eq!(info.dictionaries[0].resource_files, 1);
        assert_eq!(library.icon(0), Some(("icon.png".to_string(), b"MDD-ICON".to_vec())));
        assert_eq!(library.resource(0, "icon.png").as_deref(), Some(&b"MDD-ICON"[..]));
        std::fs::write(sub.join("Fruits.2020.ICO"), b"SIDECAR-ICON").unwrap();
        assert_eq!(library.icon(0).unwrap().0, "Fruits.2020.ICO");

        let found = library.lookup("APPLE");
        assert_eq!(found.len(), 1);
        assert!(library.definition(found[0].dict_id, "APPLE").unwrap().html.contains("A fruit"));
        let found = library.lookup("apples");
        assert!(library.definition(found[0].dict_id, "apples").unwrap().html.contains("A fruit"));
        assert!(library.lookup("durian").is_empty());
        assert_eq!(library.similar("aple", 8), ["Apple"]);
        assert_eq!(library.similar("appels", 8), ["apples", "Apple"]);
        assert_eq!(library.similar("bananna", 8), ["Banana"]);
        assert_eq!(library.similar("cehrry", 8), ["cherry"]);
        assert!(library.similar("durian", 8).is_empty());
        let banana = crate::protocol::serve_resource(Some(&library), "/0/", Some("entry=Banana"));
        let banana = String::from_utf8(banana.into_body()).unwrap();
        assert!(banana.contains("<img src=./img/a.png>"));

        let page = crate::protocol::serve_resource(Some(&library), "/0/", Some("entry=%61pples"));
        assert_eq!(page.status(), 200);
        assert_eq!(page.headers()["Content-Type"], "text/html; charset=utf-8");
        assert_eq!(page.headers()["Cache-Control"], "no-store");
        let csp = page.headers()["Content-Security-Policy"].to_str().unwrap();
        assert!(csp.contains("sandbox allow-scripts;"));
        assert!(csp.contains("script-src 'unsafe-inline' mdict: http://mdict.localhost;"));
        let html = String::from_utf8(page.into_body()).unwrap();
        assert!(html.contains("<img src=\"img/a.png\">"));
        assert!(html.contains("<script src=\"toggle.js\"></script>"));
        assert_eq!(
            crate::protocol::serve_resource(Some(&library), "/0/", Some("entry=durian")).status(),
            404
        );
        let about = crate::protocol::serve_resource(Some(&library), "/0/", Some("about"));
        assert_eq!(about.status(), 200);
        assert!(String::from_utf8(about.into_body()).unwrap().contains("4 entries"));
        assert_eq!(crate::protocol::serve_resource(Some(&library), "/1/", Some("about")).status(), 404);

        assert_eq!(library.suggest("ap", 10, None, false), vec!["Apple", "apples"]);
        assert_eq!(library.suggest("B", 10, None, false), vec!["Banana"]);
        assert_eq!(library.suggest("", 3, None, false), vec!["Apple", "apples", "Banana"]);
        assert_eq!(library.suggest("", 3, Some(0), false), vec!["Apple", "apples", "Banana"]);
        assert!(library.suggest("", 3, Some(1), false).is_empty());
        assert_eq!(library.browse("apples", true, 10, None), vec!["Banana", "cherry"]);
        assert_eq!(library.browse("Banana", true, 1, None), vec!["cherry"]);
        assert_eq!(library.browse("cherry", false, 2, None), vec!["apples", "Banana"]);
        assert_eq!(library.browse("bz", false, 10, None), vec!["Apple", "apples", "Banana"]);
        assert!(library.browse("apple", false, 10, None).is_empty());
        let group = |prefix: &str, count: usize| (prefix.to_string(), count);
        assert_eq!(library.groups("", None), vec![group("a", 2), group("b", 1), group("c", 1)]);
        assert_eq!(library.groups("A", None), vec![group("ap", 2)]);
        assert_eq!(library.groups("apple", None), vec![group("apple", 1), group("apples", 1)]);
        assert!(library.groups("", Some(1)).is_empty());
        // A hidden dictionary is left out of lookups and the word index, unless chosen.
        library.hide_files(&[library.info().dictionaries[0].file.clone()]);
        assert!(library.lookup("apple").is_empty());
        assert!(library.suggest("ap", 10, None, false).is_empty());
        assert!(library.groups("", None).is_empty());
        assert!(library.similar("aple", 8).is_empty());
        library.set_hidden(&[]);
        assert_eq!(library.lookup("apple").len(), 1);

        assert_eq!(library.resource(0, "img/a.png").as_deref(), Some(&b"PNG"[..]));
        assert_eq!(library.resource(0, "/IMG/A.PNG").as_deref(), Some(&b"PNG"[..]));
        // Files next to the .mdx take precedence over the .mdd.
        assert_eq!(library.resource(0, "x.css").as_deref(), Some(&b"FILE-CSS"[..]));
        std::fs::write(sub.join("Fruits.2020.css"), b".fruit { color: red; }").unwrap();
        let stylesheet = crate::protocol::serve_resource(Some(&library), "/0/fruits.css", None);
        assert_eq!(stylesheet.status(), 200);
        assert_eq!(stylesheet.headers()["Content-Type"], "text/css; charset=utf-8");
        assert_eq!(stylesheet.body(), b".fruit { color: red; }");
        assert!(library.resource(0, "unrelated.css").is_none());
        assert!(library.resource(0, "../fruits.mdx").is_none());

        // Picking only the .mdx still brings its .mdd and sidecar files, but not its neighbours.
        let picked = sub.join("Fruits.2020.mdx");
        std::fs::write(sub.join("Other.mdx"), build(&entries, &mdx)).unwrap();
        let missing = sub.join("missing.mdx");
        let library = Library::load_files(vec![picked.clone(), missing.clone(), picked.clone()], Folding::default()).unwrap();
        let info = library.info();
        assert_eq!(info.dictionaries.len(), 1);
        assert_eq!(info.dictionaries[0].file, picked.to_string_lossy());
        assert_eq!(info.dictionaries[0].resource_files, 1);
        assert_eq!(info.errors.len(), 1);
        assert_eq!(library.resource(0, "img/a.png").as_deref(), Some(&b"PNG"[..]));
        assert_eq!(library.resource(0, "x.css").as_deref(), Some(&b"FILE-CSS"[..]));
        assert!(Library::load_files(vec![missing], Folding::default()).is_err());

        std::fs::remove_dir_all(dir).unwrap();
    }
}
