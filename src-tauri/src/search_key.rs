//! Search keys: how headwords and typed words are compared in the word index. Settings ›
//! Looking up chooses what is ignored: punctuation, accents, and the difference between
//! Traditional and Simplified Chinese characters. `web/worker.js` makes the same keys.

use regex::Regex;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

// Traditional and Simplified Chinese characters, one pair per line, from OpenCC's
// TSCharacters.txt (Apache License 2.0, see resources/OpenCC-LICENSE.txt).
const TRADITIONAL_SIMPLIFIED: &str = include_str!("../resources/traditional-simplified.txt");

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Folding {
    pub punctuation: bool,
    pub accents: bool,
    pub chinese: bool,
}

/// The part of an index key that searches compare: the key without the headword's own
/// spelling, which `Folding::index_key` adds after a NUL.
pub fn folded(key: &str) -> &str {
    key.split('\0').next().unwrap_or(key)
}

impl Folding {
    /// The key of a whole word, such as a lookup: lowercase and trimmed, with what the settings
    /// ignore taken out. A word that would be left empty, such as "!!", keeps its characters.
    pub fn word(&self, text: &str) -> String {
        self.fold(text, false)
    }

    /// The key of a prefix typed in the search box. A trailing space is kept: the word group
    /// "in " holds "in a way", not "inch".
    pub fn prefix(&self, text: &str) -> String {
        self.fold(text, true)
    }

    /// A headword's key in the index: its `word` key, then a NUL and its own lowercase
    /// spelling when that differs. So "café" and "cafe" are both found by "cafe", stay two
    /// words in the index, and sort next to each other.
    pub fn index_key(&self, text: &str) -> String {
        let key = self.word(text);
        let plain = text.trim().to_lowercase();
        if key == plain {
            key
        } else {
            format!("{key}\0{plain}")
        }
    }

    /// Whether an index key is the headword `text` itself, not only one that folds the same.
    pub fn is_exact(&self, key: &str, text: &str) -> bool {
        let plain = text.trim().to_lowercase();
        match key.split_once('\0') {
            Some((_, spelling)) => spelling == plain,
            None => key == plain,
        }
    }

    fn fold(&self, text: &str, prefix: bool) -> String {
        let lower = text.to_lowercase();
        let plain = if prefix { lower.trim_start() } else { lower.trim() };
        if !self.punctuation && !self.accents && !self.chinese {
            return plain.to_string();
        }
        let mut text: String = if self.accents && !plain.is_ascii() { without_accents(plain) } else { plain.to_string() };
        if self.chinese && !text.is_ascii() {
            let table = simplified();
            text = text.chars().map(|ch| table.get(&ch).copied().unwrap_or(ch)).collect();
        }
        if self.punctuation {
            text = without_punctuation(&text, prefix);
        }
        if text.trim().is_empty() {
            plain.to_string()
        } else {
            text
        }
    }
}

/// Accents on Latin, Greek and Cyrillic letters, and Hebrew and Arabic vowel marks, are
/// dropped: "café" becomes "cafe". Marks that make other letters, such as Japanese dakuten or
/// Indic vowel signs, and the Cyrillic short i (й), are kept.
fn without_accents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut base = ' ';
    for ch in text.nfd() {
        let code = ch as u32;
        let accent = matches!(code,
            0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
            | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7
            | 0x0610..=0x061A | 0x0640 | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4
            | 0x06E7..=0x06E8 | 0x06EA..=0x06ED);
        let short_i = code == 0x0306 && matches!(base, 'и' | 'И');
        if accent && !short_i {
            continue;
        }
        base = ch;
        out.push(match ch {
            'ø' => 'o',
            'ł' | 'ŀ' => 'l',
            'đ' => 'd',
            'ħ' => 'h',
            'ı' => 'i',
            other => other,
        });
    }
    out.nfc().collect()
}

/// Punctuation and symbols are dropped, and runs of spaces become one, without spaces at the
/// start (or the end, for a whole word).
fn without_punctuation(text: &str, prefix: bool) -> String {
    static PUNCTUATION: OnceLock<Regex> = OnceLock::new();
    let text: String = if text.is_ascii() {
        text.chars().filter(|ch| !ch.is_ascii_punctuation()).collect()
    } else {
        PUNCTUATION.get_or_init(|| Regex::new(r"[\p{P}\p{S}]").unwrap()).replace_all(text, "").into_owned()
    };
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_whitespace() {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.push(ch);
        }
    }
    if !prefix && out.ends_with(' ') {
        out.pop();
    }
    out
}

/// Traditional characters with their simplified forms. A character that is also used as it
/// is, such as 乾, is in the table only when OpenCC lists another form first.
fn simplified() -> &'static HashMap<char, char> {
    static TABLE: OnceLock<HashMap<char, char>> = OnceLock::new();
    TABLE.get_or_init(|| {
        TRADITIONAL_SIMPLIFIED
            .lines()
            .filter_map(|line| {
                let mut chars = line.chars();
                Some((chars.next()?, chars.next()?))
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Folding = Folding { punctuation: true, accents: true, chinese: true };

    #[test]
    fn folds_what_the_settings_ignore() {
        assert_eq!(Folding::default().word("  “Kamehameha the Great.” "), "“kamehameha the great.”");
        assert_eq!(ALL.word("“Kamehameha the Great.”"), "kamehameha the great");
        assert_eq!(ALL.prefix("Kamehameha "), "kamehameha ");
        assert_eq!(ALL.word("e-mail"), "email");
        assert_eq!(ALL.word("A – B"), "a b");
        assert_eq!(ALL.word("!!"), "!!");
        assert_eq!(ALL.word("Café"), "cafe");
        assert_eq!(ALL.word("Ångström"), "angstrom");
        assert_eq!(ALL.word("Øre"), "ore");
        assert_eq!(ALL.word("ёлка"), "елка");
        assert_eq!(ALL.word("йод"), "йод");
        assert_eq!(ALL.word("किताब"), "किताब");
        assert_eq!(ALL.word("が"), "が");
        assert_eq!(ALL.word("한국어"), "한국어");
        assert_eq!(ALL.word("漢字"), "汉字");
        assert_eq!(ALL.word("汉字"), "汉字");
        assert_eq!(Folding { chinese: false, ..ALL }.word("漢字"), "漢字");

        assert_eq!(ALL.index_key("apple"), "apple");
        assert_eq!(ALL.index_key("Café"), "cafe\0café");
        assert!(ALL.is_exact("cafe\0café", "CAFÉ"));
        assert!(!ALL.is_exact("cafe\0café", "cafe"));
        assert!(ALL.is_exact("cafe", "Cafe"));
        assert_eq!(folded("cafe\0café"), "cafe");
        assert!(simplified().len() > 2000);
    }
}
