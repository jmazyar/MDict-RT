//! A collection of MDict dictionaries loaded from a folder.

mod resources;
mod search;

use crate::headwords::Headwords;
use crate::mdict::MdictFile;
use crate::search_key::Folding;
use crate::word_cache;
use resources::{normalize_resource, Resources};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

// archive_tools.rs (desktop only) uses these too.
#[cfg(desktop)]
pub(crate) use resources::{bundled_icon, ICON_FORMATS};
pub(crate) use resources::{icon_candidates, matching_icon};

/// How deep sub-folders are searched for `.mdx` files.
pub(crate) const MAX_SCAN_DEPTH: usize = 6;
/// How many dictionaries are read at once.
#[cfg(any(target_os = "android", target_os = "ios"))]
const MAX_LOAD_THREADS: usize = 2;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
const MAX_LOAD_THREADS: usize = 4;
/// How many `@@@LINK=` redirects are followed for one entry.
const MAX_REDIRECTS: usize = 5;
/// How many recent lookups are kept, with the definitions built for them.
const RECENT_LOOKUPS: usize = 8;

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

pub struct Library {
    folder: PathBuf,
    /// What searches ignore, from Settings › Searching, fixed when the library opens.
    folding: Folding,
    dictionaries: Vec<Dictionary>,
    errors: Vec<String>,
    /// The recent lookups, newest first, one for each word, with the definitions built for
    /// them so far. Lookups run on several threads and the page can ask for two at once (or
    /// look up the current word again while a newer lookup runs), so a definition is built
    /// from the lookup of its own word, not only the newest one.
    recent: Mutex<Vec<RecentLookup>>,
    lookups: AtomicUsize,
}

/// What `lookup_with` found, kept for a few lookups: each entry frame then asks for its own
/// definition, which is built only when its section opens.
struct RecentLookup {
    /// The number the lookup was started as.
    number: usize,
    word: String,
    also: Vec<String>,
    /// The dictionaries that have the word, in order.
    matched: Vec<usize>,
    /// The definitions built so far.
    built: Vec<Definition>,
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

impl Dictionary {
    /// Loads the `.mdx` at `path`; `listing` is its folder's files, listed once for all the
    /// dictionaries in it.
    fn load(path: &Path, folding: Folding, listing: &[(PathBuf, bool)]) -> Result<Self, String> {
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

        let mdd_paths = resource_files_in(listing, &stem);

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

    /// Whether `definitions` would find anything, without building it: the same walk, with
    /// the same redirects and `seen` entries, stopping at the first entry it would show. An
    /// entry that cannot be read counts, as `definitions` shows an error for it; a redirect to
    /// a word that is not there does not.
    fn has_entries(&self, word: &str, folding: Folding, depth: usize, seen: &mut HashSet<u32>) -> bool {
        for index in self.matching(word, folding) {
            if !seen.insert(index) {
                continue;
            }
            // Only whether it is a redirect: the text without the stylesheet expanded, which is
            // the same when it has no `N` marker (`apply_stylesheet` leaves it as it is).
            let text = match self.mdx.source_text(index as usize) {
                Ok(text) if !text.contains('`') => text,
                Ok(_) => match self.mdx.record_text(index as usize) {
                    Ok(text) => text,
                    Err(_) => return true,
                },
                Err(_) => return true,
            };
            match text.trim_start().strip_prefix("@@@LINK=") {
                Some(target) if depth < MAX_REDIRECTS => {
                    let target = target.lines().next().unwrap_or("").trim();
                    if self.has_entries(target, folding, depth + 1, seen) {
                        return true;
                    }
                }
                Some(_) => {}
                None => return true,
            }
        }
        false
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
        // Every part must be a name valid on every system: Windows drops a trailing dot or
        // space and reads `name:stream`, so `x.mdx.` or `x.mdx::$DATA` would open `x.mdx`
        // while passing the extension check below.
        if relative.is_empty() || !path.components().all(|part| match part {
            Component::Normal(name) => name.to_str().is_some_and(crate::files::valid_component),
            _ => false,
        }) {
            return None;
        }
        // Dictionary files are read through the reader, never sent whole to a page.
        if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("mdx") || ext.eq_ignore_ascii_case("mdd")) {
            return None;
        }
        crate::files::find_file(&self.dir.join(path))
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
        crate::files::find_file(&self.path.with_extension("css"))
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
/// Used by the desktop tools; the library lists each folder once (`resource_files_in`).
#[cfg(desktop)]
pub(crate) fn find_resource_files(dir: &Path, stem: &str) -> Vec<PathBuf> {
    resource_files_in(&crate::files::children(dir), stem)
}

/// `find_resource_files` in a folder already listed.
fn resource_files_in(listing: &[(PathBuf, bool)], stem: &str) -> Vec<PathBuf> {
    let stem = stem.to_lowercase();
    let mut found: Vec<(u32, PathBuf)> = Vec::new();
    for (path, is_dir) in listing {
        if *is_dir {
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
            if crate::files::is_file(path) {
                found.push((order, path.clone()));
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

/// Adds a finished lookup to `recent` (newest first): it replaces an older lookup of the same
/// word, and is left out when a newer lookup of that word has already finished. Only the
/// newest `RECENT_LOOKUPS` are kept, so old definitions are freed.
fn remember(recent: &mut Vec<RecentLookup>, lookup: RecentLookup) {
    if recent.iter().any(|other| other.word == lookup.word && other.number > lookup.number) {
        return;
    }
    recent.retain(|other| other.word != lookup.word);
    let at = recent.partition_point(|other| other.number > lookup.number);
    recent.insert(at, lookup);
    recent.truncate(RECENT_LOOKUPS);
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
        // Each folder is listed once, however many dictionaries it holds, for their `.mdd` files.
        let mut listings: HashMap<PathBuf, Vec<(PathBuf, bool)>> = HashMap::new();
        for path in files {
            let dir = path.parent().unwrap_or(Path::new("."));
            if !listings.contains_key(dir) {
                listings.insert(dir.to_path_buf(), crate::files::children(dir));
            }
        }
        let next = AtomicUsize::new(0);
        let slots: Vec<Mutex<Option<Result<Dictionary, String>>>> =
            files.iter().map(|_| Mutex::new(None)).collect();
        std::thread::scope(|scope| {
            for _ in 0..threads {
                scope.spawn(|| loop {
                    let at = next.fetch_add(1, Ordering::Relaxed);
                    let Some(path) = files.get(at) else { break };
                    let dir = path.parent().unwrap_or(Path::new("."));
                    let listing = listings.get(dir).map(Vec::as_slice).unwrap_or_default();
                    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| Dictionary::load(path, folding, listing)))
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
            recent: Mutex::default(),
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

    /// The dictionaries that contain `word`. The lookup is kept until the next one, and each
    /// entry frame then asks for its own definition (`definition`). The app uses
    /// `lookup_with`; this is for the tests.
    #[cfg(test)]
    pub fn lookup(&self, word: &str) -> Vec<Match> {
        self.lookup_with(word, &[])
    }

    /// Like `lookup`, with the entries of `also` after the word's own in each dictionary, such
    /// as the English base forms the page found ("run" for "running"). A dictionary that has
    /// only those counts too.
    pub fn lookup_with(&self, word: &str, also: &[String]) -> Vec<Match> {
        let started = self.lookups.fetch_add(1, Ordering::Relaxed) + 1;
        // Only which dictionaries have the word: each definition is built when its section
        // opens (`definition`), so a word in many dictionaries does not read them all at once.
        let matched: Vec<usize> = (0..self.dictionaries.len())
            .filter(|&id| !self.dictionaries[id].hidden.load(Ordering::Relaxed))
            .filter(|&id| self.has_definition(id, word, also))
            .collect();
        let matches = matched.iter().map(|&dict_id| Match { dict_id }).collect();
        let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
        remember(&mut recent, RecentLookup { number: started, word: word.to_string(), also: also.to_vec(), matched, built: Vec::new() });
        matches
    }

    pub fn definition(&self, id: usize, word: &str) -> Option<Definition> {
        // A dictionary the word's lookup found gets that lookup's other words too, such as base
        // forms; others, as before, only the word's own entries.
        let (number, also) = {
            let recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
            match recent.iter().find(|lookup| lookup.word == word) {
                Some(lookup) if lookup.matched.contains(&id) => {
                    if let Some(found) = lookup.built.iter().find(|definition| definition.dict_id == id) {
                        return Some(found.clone());
                    }
                    (Some(lookup.number), lookup.also.clone())
                }
                _ => (None, Vec::new()),
            }
        };
        // Built without holding the lock, so other sections and lookups do not wait for it.
        let definition = self.read_definition(id, word, &also)?;
        if let Some(number) = number {
            let mut recent = self.recent.lock().unwrap_or_else(|e| e.into_inner());
            // Kept for the frame's later requests, unless the lookup has been replaced or dropped.
            if let Some(lookup) = recent.iter_mut().find(|lookup| lookup.number == number) {
                if !lookup.built.iter().any(|built| built.dict_id == id) {
                    lookup.built.push(definition.clone());
                }
            }
        }
        Some(definition)
    }

    /// Whether `read_definition` would find anything, without building the definition.
    fn has_definition(&self, id: usize, word: &str, also: &[String]) -> bool {
        let Some(dictionary) = self.dictionaries.get(id) else { return false };
        // The same set for all the words, as in `read_definition`.
        let mut seen = HashSet::new();
        dictionary.has_entries(word, self.folding, 0, &mut seen)
            || also.iter().any(|other| dictionary.has_entries(other, self.folding, 0, &mut seen))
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
    fn a_lookup_finds_only_dictionaries_with_something_to_show() {
        let dir = std::env::temp_dir().join(format!("mdict-rt-lazy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let options = Options { v2: true, utf16: false, encrypt_index: false, compression: 2, title: "Links" };
        let entries: [(&str, &[u8]); 4] = [
            ("alias", b"@@@LINK=real\r\n"),
            ("ghost", b"@@@LINK=nowhere\r\n"),
            ("loop", b"@@@LINK=loop\r\n"),
            ("real", b"<p>found</p>"),
        ];
        std::fs::write(dir.join("Links.mdx"), build(&entries, &options)).unwrap();
        let library = Library::load(&dir, Folding::default()).unwrap();
        // A redirect to a missing word, or to itself, has nothing to show.
        assert!(library.lookup("ghost").is_empty());
        assert!(library.lookup("loop").is_empty());
        assert_eq!(library.lookup_with("ghost", &["alias".into()]).len(), 1);
        // Built when asked for, with the lookup's other words, and kept for the next request.
        assert!(library.definition(0, "ghost").unwrap().html.contains("found"));
        assert!(library.definition(0, "ghost").unwrap().html.contains("found"));
        assert_eq!(library.lookup("alias").len(), 1);
        assert!(library.definition(0, "alias").unwrap().html.contains("found"));
        // A newer lookup of another word does not take the other words from an earlier one,
        // as when two lookups finish out of order.
        assert_eq!(library.lookup_with("ghost", &["alias".into()]).len(), 1);
        assert_eq!(library.lookup("real").len(), 1);
        assert!(library.definition(0, "ghost").unwrap().html.contains("found"));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn keeps_a_few_recent_lookups_one_for_each_word() {
        let lookup = |number: usize, word: &str| RecentLookup {
            number,
            word: word.into(),
            also: Vec::new(),
            matched: Vec::new(),
            built: Vec::new(),
        };
        let mut recent = Vec::new();
        remember(&mut recent, lookup(2, "b"));
        // An older lookup that finishes later goes after the newer one.
        remember(&mut recent, lookup(1, "a"));
        // An older lookup of a word looked up again since is left out.
        remember(&mut recent, lookup(0, "b"));
        let words = |recent: &Vec<RecentLookup>| recent.iter().map(|l| (l.number, l.word.clone())).collect::<Vec<_>>();
        assert_eq!(words(&recent), [(2, "b".to_string()), (1, "a".to_string())]);
        remember(&mut recent, lookup(3, "a"));
        assert_eq!(words(&recent), [(3, "a".to_string()), (2, "b".to_string())]);
        for number in 4..20 {
            remember(&mut recent, lookup(number, &number.to_string()));
        }
        assert_eq!(recent.len(), RECENT_LOOKUPS);
        assert_eq!(recent[0].number, 19);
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
