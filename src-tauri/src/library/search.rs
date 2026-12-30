//! Searching the word index: suggestions as a word is typed, browsing and grouping the
//! index, and similar spellings for a word with no entry.

use super::Library;
use crate::headwords::WordList;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap, HashMap, HashSet};

impl Library {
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
