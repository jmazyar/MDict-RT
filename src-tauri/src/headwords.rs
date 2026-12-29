//! The headwords of one dictionary, packed to use little memory: all of them in one string,
//! with where each ends, instead of a string of their own for every headword. A library can
//! hold millions of headwords, and on a phone the memory of so many small strings counts.
//! The packed lists are also what word_cache.rs saves between starts.

use crate::search_key::Folding;

/// In `lower_of`: the headword is already lowercase.
const SAME: u32 = u32::MAX;

pub(crate) struct Headwords {
    /// Each entry's headword as written, trimmed, one after another; entry `i` ends at
    /// `ends[i]`.
    pub(crate) text: String,
    pub(crate) ends: Vec<u32>,
    /// The lowercase forms of the headwords that are not lowercase already, packed the same way.
    pub(crate) lower_text: String,
    pub(crate) lower_ends: Vec<u32>,
    /// For each entry, the place of its lowercase form in `lower_ends`, or `SAME`.
    pub(crate) lower_of: Vec<u32>,
    /// The entries sorted by their lowercase headword (then by entry): the word index.
    pub(crate) sorted: Vec<u32>,
    /// The headwords as Settings › Searching reads them, only for those that read differently,
    /// such as "kamehameha the great" for “Kamehameha the Great.”: sorted, packed the same way,
    /// with their entries in `folded_entries`. Searches look in both lists.
    pub(crate) folded_text: String,
    pub(crate) folded_ends: Vec<u32>,
    pub(crate) folded_entries: Vec<u32>,
}

/// The `at`th string packed in `text` with `ends`. Callers keep `at` below `ends.len()`, and
/// `check` made sure every end is on a character boundary.
fn packed<'a>(text: &'a str, ends: &[u32], at: usize) -> &'a str {
    let start = if at == 0 { 0 } else { ends[at - 1] as usize };
    &text[start..ends[at] as usize]
}

/// Adds `word` to a packed list.
fn pack(text: &mut String, ends: &mut Vec<u32>, word: &str) -> Result<(), String> {
    text.push_str(word);
    ends.push(u32::try_from(text.len()).map_err(|_| "the headwords are too long")?);
    Ok(())
}

/// Whether `ends` packs strings in `text`: in order, on character boundaries, up to its end.
fn packs(text: &str, ends: &[u32]) -> bool {
    ends.windows(2).all(|pair| pair[0] <= pair[1])
        && ends.last().map_or(text.is_empty(), |&last| last as usize == text.len())
        && ends.iter().all(|&end| text.is_char_boundary(end as usize))
}

impl Headwords {
    /// Packs the headwords of a dictionary's entries, in entry order.
    pub(crate) fn build<'a>(written: impl Iterator<Item = &'a str>, folding: Folding) -> Result<Self, String> {
        let mut words = Self {
            text: String::new(),
            ends: Vec::new(),
            lower_text: String::new(),
            lower_ends: Vec::new(),
            lower_of: Vec::new(),
            sorted: Vec::new(),
            folded_text: String::new(),
            folded_ends: Vec::new(),
            folded_entries: Vec::new(),
        };
        let mut folded: Vec<(String, u32)> = Vec::new();
        for (entry, word) in written.enumerate() {
            let entry = u32::try_from(entry).map_err(|_| "too many entries")?;
            let word = word.trim();
            pack(&mut words.text, &mut words.ends, word)?;
            // Most headwords are lowercase ASCII already, and need no lowercase copy made.
            let lower = if word.bytes().all(|b| b.is_ascii() && !b.is_ascii_uppercase()) {
                std::borrow::Cow::Borrowed(word)
            } else {
                std::borrow::Cow::Owned(word.to_lowercase())
            };
            if lower == word {
                words.lower_of.push(SAME);
            } else {
                words.lower_of.push(words.lower_ends.len() as u32);
                pack(&mut words.lower_text, &mut words.lower_ends, &lower)?;
            }
            if let Some(read) = folding.changed_word(&lower) {
                folded.push((read, entry));
            }
        }
        // The headwords are mostly in order already, which this sort is quick for.
        let mut sorted: Vec<u32> = (0..words.ends.len() as u32).collect();
        sorted.sort_by(|&a, &b| words.plain(a).cmp(words.plain(b)).then(a.cmp(&b)));
        words.sorted = sorted;
        folded.sort_unstable();
        for (read, entry) in folded {
            pack(&mut words.folded_text, &mut words.folded_ends, &read)?;
            words.folded_entries.push(entry);
        }
        Ok(words)
    }

    /// The lists as saved (word_cache.rs), if they fit together: `None` for a damaged file.
    pub(crate) fn check(self) -> Option<Self> {
        let count = self.ends.len();
        let fits = packs(&self.text, &self.ends)
            && packs(&self.lower_text, &self.lower_ends)
            && packs(&self.folded_text, &self.folded_ends)
            && self.lower_of.len() == count
            && self.lower_of.iter().all(|&at| at == SAME || (at as usize) < self.lower_ends.len())
            && self.sorted.len() == count
            && self.sorted.iter().all(|&entry| (entry as usize) < count)
            && self.folded_entries.len() == self.folded_ends.len()
            && self.folded_entries.iter().all(|&entry| (entry as usize) < count);
        fits.then_some(self)
    }

    /// The number of entries.
    pub(crate) fn len(&self) -> usize {
        self.ends.len()
    }

    /// An entry's headword as written, trimmed.
    pub(crate) fn written(&self, entry: u32) -> &str {
        packed(&self.text, &self.ends, entry as usize)
    }

    /// An entry's headword in lowercase, as the word index sorts it.
    pub(crate) fn plain(&self, entry: u32) -> &str {
        match self.lower_of[entry as usize] {
            SAME => self.written(entry),
            at => packed(&self.lower_text, &self.lower_ends, at as usize),
        }
    }

    /// The word index: (lowercase headword, entry), sorted.
    pub(crate) fn index(&self) -> WordList<'_> {
        WordList { words: self, folded: false, start: 0, end: self.sorted.len() }
    }

    /// The headwords that Settings › Searching reads differently: (as it reads them, entry),
    /// sorted.
    pub(crate) fn folded(&self) -> WordList<'_> {
        WordList { words: self, folded: true, start: 0, end: self.folded_entries.len() }
    }
}

/// A part of one of the sorted lists of `Headwords`: pairs of (headword, entry).
#[derive(Clone, Copy)]
pub(crate) struct WordList<'a> {
    words: &'a Headwords,
    folded: bool,
    start: usize,
    end: usize,
}

impl<'a> WordList<'a> {
    fn at(&self, at: usize) -> (&'a str, u32) {
        let words = self.words;
        if self.folded {
            (packed(&words.folded_text, &words.folded_ends, at), words.folded_entries[at])
        } else {
            let entry = words.sorted[at];
            (words.plain(entry), entry)
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.end - self.start
    }

    pub(crate) fn get(&self, at: usize) -> Option<(&'a str, u32)> {
        (at < self.len()).then(|| self.at(self.start + at))
    }

    pub(crate) fn first(&self) -> Option<(&'a str, u32)> {
        self.get(0)
    }

    pub(crate) fn iter(self) -> impl DoubleEndedIterator<Item = (&'a str, u32)> + 'a {
        (self.start..self.end).map(move |at| self.at(at))
    }

    /// The number of headwords at the start for which `before` holds, as `slice::partition_point`.
    pub(crate) fn partition_point(&self, before: impl Fn(&str) -> bool) -> usize {
        let (mut low, mut high) = (self.start, self.end);
        while low < high {
            let middle = low + (high - low) / 2;
            if before(self.at(middle).0) {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        low - self.start
    }

    /// The headwords from `from` up to `to`, counted from the start.
    pub(crate) fn slice(&self, from: usize, to: usize) -> Self {
        let to = to.min(self.len());
        Self { start: self.start + from.min(to), end: self.start + to, ..*self }
    }

    /// The headwords equal to `key`.
    pub(crate) fn equal(&self, key: &str) -> Self {
        let from = self.partition_point(|word| word < key);
        let rest = self.slice(from, self.len());
        rest.slice(0, rest.partition_point(|word| word == key))
    }

    /// The headwords starting with `prefix`.
    pub(crate) fn starting(&self, prefix: &str) -> Self {
        let from = self.partition_point(|word| word < prefix);
        let rest = self.slice(from, self.len());
        rest.slice(0, rest.partition_point(|word| word.starts_with(prefix)))
    }
}

/// Whether a list is sorted, for the tests.
#[cfg(test)]
fn in_order(list: WordList<'_>) -> bool {
    let pairs: Vec<_> = list.iter().collect();
    pairs.windows(2).all(|pair| pair[0] <= pair[1])
}

#[cfg(test)]
mod tests {
    use super::*;

    const FOLDING: Folding = Folding { punctuation: true, accents: true, chinese: false };

    #[test]
    fn packs_and_sorts_the_headwords() {
        let written = ["Zebra", " apple ", "Éclair", "bank (1)", "bank", "“Quoted.”", "apple"];
        let words = Headwords::build(written.iter().copied(), FOLDING).unwrap();
        assert_eq!(words.len(), written.len());
        assert_eq!(words.written(1), "apple");
        assert_eq!(words.plain(0), "zebra");
        assert_eq!(words.plain(4), "bank");
        // Only headwords that are not lowercase already get a lowercase copy.
        assert_eq!(words.lower_ends.len(), 3);
        let index: Vec<_> = words.index().iter().collect();
        assert_eq!(index[0], ("apple", 1));
        assert_eq!(index[1], ("apple", 6));
        assert!(in_order(words.index()) && in_order(words.folded()));
        assert_eq!(words.index().equal("apple").len(), 2);
        assert_eq!(words.index().starting("bank").iter().map(|(_, entry)| entry).collect::<Vec<_>>(), [4, 3]);
        assert_eq!(words.index().equal("missing").len(), 0);
        assert_eq!(words.folded().equal("eclair").first(), Some(("eclair", 2)));
        assert_eq!(words.folded().equal("quoted").first(), Some(("quoted", 5)));
        let before = words.index().partition_point(|word| word < "b");
        assert_eq!(words.index().get(before), Some(("bank", 4)));
        assert_eq!(words.index().slice(before, 99).len(), written.len() - before);
    }

    #[test]
    fn refuses_lists_that_do_not_fit() {
        let fresh = || Headwords::build(["Ab", "cd"].into_iter(), FOLDING).unwrap();
        assert!(fresh().check().is_some());
        let mut broken = fresh();
        broken.ends[0] = 9;
        assert!(broken.check().is_none());
        let mut broken = fresh();
        broken.sorted[1] = 2;
        assert!(broken.check().is_none());
        let mut broken = fresh();
        broken.lower_of[1] = 5;
        assert!(broken.check().is_none());
        let mut broken = Headwords::build(["é"].into_iter(), FOLDING).unwrap();
        broken.ends[0] = 1;
        broken.text = "é".into();
        assert!(broken.check().is_none());
    }
}
