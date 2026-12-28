use serde::Serialize;
use std::{collections::HashMap, io::Read, sync::OnceLock};

// resources/dt.json, compressed with brotli by build.rs.
const DT_JSON_BR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/dt.json.br"));
const VT_JSON: &str = include_str!("../resources/vt.json");
const KT_JSON: &str = include_str!("../resources/kt.json");

static DATA: OnceLock<Dataset> = OnceLock::new();

#[derive(Clone, Serialize)]
pub struct SearchResult {
    pub word: String,
    pub block: String,
    pub components: String,
    pub minimum_components: String,
}

#[derive(Clone, Serialize)]
pub struct SearchResponse {
    pub matches: Vec<SearchResult>,
    pub elapsed_ms: u128,
}

#[derive(Clone, Serialize)]
pub struct KeyboardCategory {
    pub name: String,
    pub groups: Vec<String>,
}

struct Record {
    word: String,
    components: String,
    /// The components broken down as far as the table goes, worked out once on load.
    minimum: String,
}

/// A record's word, components and minimum components with variants replaced, for
/// variant searches.
struct VariantForms {
    word: String,
    components: String,
    minimum: String,
}

struct Dataset {
    records: Vec<Record>,
    /// Position in `records` of each character's last record.
    by_word: HashMap<String, usize>,
    variants: HashMap<String, String>,
    keyboard: Vec<KeyboardCategory>,
    /// Built on the first variant search.
    variant_forms: OnceLock<Vec<VariantForms>>,
}

impl Dataset {
    fn load() -> Self {
        let mut dt_json = String::new();
        brotli::Decompressor::new(DT_JSON_BR, 64 * 1024)
            .read_to_string(&mut dt_json)
            .expect("invalid dt.json");
        let dt: Vec<String> = serde_json::from_str(&dt_json).expect("invalid dt.json");
        drop(dt_json);
        let variants: HashMap<String, String> =
            serde_json::from_str(VT_JSON).expect("invalid vt.json");
        let kt: Vec<String> = serde_json::from_str(KT_JSON).expect("invalid kt.json");

        let mut records = Vec::with_capacity(dt.len());
        let mut by_word = HashMap::with_capacity(dt.len());
        for entry in dt {
            let delimiter = entry.find(|ch| ch == '@' || ch == '!');
            let (word, components) = match delimiter {
                Some(index) => (&entry[..index], &entry[index + 1..]),
                None => (entry.as_str(), ""),
            };
            if word.is_empty() {
                continue;
            }
            by_word.insert(word.to_string(), records.len());
            records.push(Record {
                word: word.to_string(),
                components: components.to_string(),
                minimum: String::new(),
            });
        }

        // A character's minimum components come from its last record, as `by_word` points
        // there; each one is worked out once and shared by the characters built from it.
        let mut minimums: Vec<Option<String>> = vec![None; records.len()];
        for at in 0..records.len() {
            fill_minimum(&records, &by_word, by_word[&records[at].word], &mut minimums);
        }
        for record in &mut records {
            record.minimum = minimums[by_word[&record.word]].clone().unwrap_or_default();
        }
        drop(minimums);

        let keyboard = kt
            .iter()
            .map(|entry| {
                let (name, content) = entry.split_once(':').unwrap_or((entry, ""));
                KeyboardCategory {
                    name: name
                        .split_once(',')
                        .map(|(_, name)| name)
                        .unwrap_or(name)
                        .trim()
                        .to_string(),
                    groups: content
                        .split(',')
                        .map(str::trim)
                        .filter(|group| !group.is_empty())
                        .map(str::to_string)
                        .collect(),
                }
            })
            .collect();

        Self {
            records,
            by_word,
            variants,
            keyboard,
            variant_forms: OnceLock::new(),
        }
    }

    fn variant_forms(&self) -> &[VariantForms] {
        self.variant_forms.get_or_init(|| {
            self.records
                .iter()
                .map(|record| VariantForms {
                    word: self.canonical(&record.word),
                    components: self.canonical(&record.components),
                    minimum: self.canonical(&record.minimum),
                })
                .collect()
        })
    }

    fn block_number(word: &str) -> u32 {
        let code = word.chars().next().map_or(0, |ch| ch as u32);
        match code {
            0x4E00..=0x9FFF => 1,
            0x3400..=0x4DBF => 2,
            0x20000..=0x2A6DF => 3,
            0x2A700..=0x2B739 => 4,
            0x2B740..=0x2B81D => 5,
            0x2B820..=0x2CEA1 => 6,
            0x2CEB0..=0x2EBE0 => 7,
            0x30000..=0x3134A => 8,
            0x31350..=0x323AF => 9,
            0xF900..=0xFA6D | 0xFA70..=0xFAD9 => 27,
            0x2F800..=0x2FA1D => 29,
            0xF0220..=0x108FC4 => 30,
            _ => 0,
        }
    }

    fn block_name(word: &str) -> &'static str {
        match Self::block_number(word) {
            1 => "BMP",
            2 => "ExA",
            3 => "ExB",
            4 => "ExC",
            5 => "ExD",
            6 => "ExE",
            7 => "ExF",
            8 => "ExG",
            9 => "ExH",
            27 | 28 | 29 => "CMP",
            30 => "SUP",
            _ => "OTH",
        }
    }

    fn canonical(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let mut buffer = [0; 4];
        for ch in text.chars() {
            match self.variants.get(&*ch.encode_utf8(&mut buffer)) {
                Some(variant) => out.push_str(variant),
                None => out.push(ch),
            }
        }
        out
    }
}

/// Works out the minimum components of the record at `at`, and of the characters it is
/// built from, into `minimums`. A character found again while its own is being worked out
/// counts as nothing, so a loop in the table cannot recurse forever.
fn fill_minimum(records: &[Record], by_word: &HashMap<String, usize>, at: usize, minimums: &mut [Option<String>]) {
    if minimums[at].is_some() {
        return;
    }
    minimums[at] = Some(String::new());
    let mut result = String::new();
    let mut buffer = [0; 4];
    for ch in records[at].components.chars() {
        match by_word.get(&*ch.encode_utf8(&mut buffer)).copied() {
            Some(child) => {
                fill_minimum(records, by_word, child, minimums);
                result.push_str(minimums[child].as_deref().unwrap_or_default());
            }
            None => result.push(ch),
        }
    }
    minimums[at] = Some(result);
}

fn data() -> &'static Dataset {
    DATA.get_or_init(Dataset::load)
}

// `async` runs these off the main thread, so a search or the first load of the data
// does not freeze the window.
#[tauri::command(async)]
pub(crate) fn search_components(
    query: String,
    variant: bool,
    enabled_blocks: Vec<String>,
    limit: Option<usize>,
) -> SearchResponse {
    let started = std::time::Instant::now();
    let dataset = data();
    let query = query.trim();

    if query.is_empty() {
        return SearchResponse {
            matches: Vec::new(),
            elapsed_ms: started.elapsed().as_millis(),
        };
    }

    let enabled: std::collections::HashSet<&str> =
        enabled_blocks.iter().map(String::as_str).collect();
    let query_chars: Vec<char> = query.chars().collect();
    let canonical_query = if variant {
        dataset.canonical(query)
    } else {
        query.to_string()
    };

    let variant_forms: &[VariantForms] = if variant { dataset.variant_forms() } else { &[] };
    // Only what sorting needs is kept per match; results are built for the ones shown.
    let mut matches: Vec<(u32, usize, &Record, &'static str)> = Vec::new();
    for (at, record) in dataset.records.iter().enumerate() {
        let block = Dataset::block_name(&record.word);
        if !enabled.is_empty() && !enabled.contains(block) {
            continue;
        }

        // The word itself, or components that start with the query's first character and
        // contain the rest of it in order.
        let mut matched = record.word == query;
        if !matched && record.components.chars().next() == query_chars.first().copied() {
            let mut components = record.components.chars();
            matched = query_chars.iter().all(|query_char| components.any(|ch| ch == *query_char));
        }

        if !matched {
            if let Some(forms) = variant_forms.get(at) {
                matched = forms.word == canonical_query
                    || forms.components.starts_with(&canonical_query)
                    || (!forms.minimum.is_empty() && forms.minimum.contains(&canonical_query));
            }
        }

        if matched {
            matches.push((Dataset::block_number(&record.word), record.minimum.chars().count(), record, block));
        }
    }

    matches.sort_by(|a, b| (a.0, a.1, &a.2.word).cmp(&(b.0, b.1, &b.2.word)));
    let limit = limit.unwrap_or(99).min(999);
    let matches = matches
        .into_iter()
        .take(limit)
        .map(|(_, _, record, block)| SearchResult {
            word: record.word.clone(),
            block: block.to_string(),
            components: record.components.clone(),
            minimum_components: record.minimum.clone(),
        })
        .collect();

    SearchResponse {
        matches,
        elapsed_ms: started.elapsed().as_millis(),
    }
}

#[tauri::command(async)]
pub(crate) fn get_keyboard() -> Vec<KeyboardCategory> {
    data().keyboard.clone()
}

#[tauri::command(async)]
pub(crate) fn decompose(word: String) -> String {
    let dataset = data();
    // The parts a character is made of, one level down, so each click goes one step further.
    // Where the table lists other ways to split it (after a '@' or '!'), the first is used.
    // Strokes, parts with nothing below them and characters the table marks as not made
    // of parts ('╳') stay as they are.
    let parts = |text: &str| -> Option<String> {
        let &at = dataset.by_word.get(text)?;
        let first = dataset.records[at].components.split(['@', '!']).next().unwrap_or_default();
        (!first.is_empty() && first != text && first != "╳").then(|| first.to_string())
    };
    if let Some(parts) = parts(&word) {
        return parts;
    }
    // Several characters, or components typed together: each is broken down in turn.
    word.chars()
        .map(|ch| {
            let text = ch.to_string();
            parts(&text).unwrap_or(text)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way minimum components were worked out on every search before they were kept.
    fn minimum_on_demand(dataset: &Dataset, word: &str) -> String {
        let Some(&at) = dataset.by_word.get(word) else { return word.to_string() };
        let mut result = String::new();
        for ch in dataset.records[at].components.chars() {
            let component = ch.to_string();
            if dataset.by_word.contains_key(&component) {
                result.push_str(&minimum_on_demand(dataset, &component));
            } else {
                result.push(ch);
            }
        }
        result
    }

    #[test]
    fn keeps_the_same_minimum_components_and_matches() {
        let dataset = data();
        assert!(!dataset.records.is_empty());
        for record in dataset.records.iter().step_by(97) {
            assert_eq!(record.minimum, minimum_on_demand(dataset, &record.word), "{}", record.word);
        }
        assert_eq!(decompose("not a character".into()), "not a character");
        // A character is split one level into its parts, and each character of a longer
        // text in turn; a part with nothing below it stays.
        let split = |text: &str| decompose(text.into());
        let made_of = |text: &str| dataset.records[dataset.by_word[text]].components.split(['@', '!']).next().unwrap().to_string();
        let ming = made_of("明");
        assert!(!ming.is_empty() && ming != "明");
        assert_eq!(split("明"), ming);
        assert_eq!(split("明好"), format!("{ming}{}", made_of("好")));
        assert_eq!(split("一"), "一");
        assert!(!split("並").contains('@'));

        // A character is found by its components and by itself. The one with the most
        // components has few others like it, so it is within the limit.
        let record = dataset.records.iter().max_by_key(|r| r.components.chars().count()).unwrap();
        for query in [record.components.as_str(), record.word.as_str()] {
            for variant in [false, true] {
                let found = search_components(query.into(), variant, Vec::new(), Some(999));
                assert!(found.matches.iter().any(|m| m.word == record.word), "{query} {variant}");
            }
        }
    }
}
