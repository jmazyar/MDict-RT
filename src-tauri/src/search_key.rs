//! Search keys: how typed words are compared with headwords. Settings › Searching chooses
//! what is ignored: punctuation, accents, and the difference between Traditional and
//! Simplified Chinese characters. The word index itself lists the headwords as they are
//! written (library.rs). `web/worker.js` makes the same keys.

use regex::Regex;
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::OnceLock;
use unicode_normalization::{is_nfc_quick, IsNormalized, UnicodeNormalization};

// Traditional and Simplified Chinese characters, one pair per line, from OpenCC's
// TSCharacters.txt (Apache License 2.0, see resources/OpenCC-LICENSE.txt).
const TRADITIONAL_SIMPLIFIED: &str = include_str!("../resources/traditional-simplified.txt");

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Folding {
    pub punctuation: bool,
    pub accents: bool,
    pub chinese: bool,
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

    /// Whether anything is ignored at all.
    pub fn is_active(&self) -> bool {
        self.punctuation || self.accents || self.chinese
    }

    /// The key of a headword that is already lowercase and trimmed, when it is not the
    /// headword itself. Loading a library asks this for every headword, so a headword with
    /// nothing to take out costs no new string.
    pub fn changed_word(&self, plain: &str) -> Option<String> {
        match self.fold_plain(plain, false) {
            Cow::Owned(key) if key != plain => Some(key),
            _ => None,
        }
    }

    fn fold(&self, text: &str, prefix: bool) -> String {
        let lower = text.to_lowercase();
        let plain = if prefix { lower.trim_start() } else { lower.trim() };
        self.fold_plain(plain, prefix).into_owned()
    }

    /// Each step runs only when it would change something.
    fn fold_plain<'a>(&self, plain: &'a str, prefix: bool) -> Cow<'a, str> {
        if !self.is_active() {
            return Cow::Borrowed(plain);
        }
        let mut text = Cow::Borrowed(plain);
        if self.accents && !plain.is_ascii() && has_accents(plain) {
            text = Cow::Owned(without_accents(plain));
        }
        if self.chinese && !text.is_ascii() {
            let table = simplified();
            if text.chars().any(|ch| table.contains_key(&ch)) {
                let simple: String = text.chars().map(|ch| table.get(&ch).copied().unwrap_or(ch)).collect();
                text = Cow::Owned(simple);
            }
        }
        if self.punctuation && has_punctuation(&text, prefix) {
            let bare = without_punctuation(&text, prefix);
            text = Cow::Owned(bare);
        }
        if text.trim().is_empty() {
            Cow::Borrowed(plain)
        } else {
            text
        }
    }
}

/// Accents and vowel marks that `without_accents` drops.
fn is_accent(code: u32) -> bool {
    matches!(code,
        0x0300..=0x036F | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F
        | 0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C5 | 0x05C7
        | 0x0610..=0x061A | 0x0640 | 0x064B..=0x065F | 0x0670 | 0x06D6..=0x06DC | 0x06DF..=0x06E4
        | 0x06E7..=0x06E8 | 0x06EA..=0x06ED)
}

/// Whether `without_accents` would change the text: it is not in composed form, or it has
/// an accent or a letter that is replaced. Reads the text without making a new one.
fn has_accents(text: &str) -> bool {
    !matches!(is_nfc_quick(text.chars()), IsNormalized::Yes)
        || text.nfd().any(|ch| is_accent(ch as u32) || matches!(ch, 'ø' | 'ł' | 'ŀ' | 'đ' | 'ħ' | 'ı'))
}

/// Unicode punctuation and symbols, compiled once for both the check and the removal.
fn punctuation() -> &'static Regex {
    static PUNCTUATION: OnceLock<Regex> = OnceLock::new();
    PUNCTUATION.get_or_init(|| Regex::new(r"[\p{P}\p{S}]").unwrap())
}

/// Whether `without_punctuation` would change the text: punctuation or a symbol, a space
/// that is not a plain one, two spaces together, or a space at the start (or the end, for a
/// whole word).
fn has_punctuation(text: &str, prefix: bool) -> bool {
    let marks = if text.is_ascii() {
        text.bytes().any(|byte| byte.is_ascii_punctuation())
    } else {
        punctuation().is_match(text)
    };
    marks
        || text.contains("  ")
        || text.starts_with(' ')
        || (!prefix && text.ends_with(' '))
        || text.chars().any(|ch| ch.is_whitespace() && ch != ' ')
}

/// Accents on Latin, Greek and Cyrillic letters, and Hebrew and Arabic vowel marks, are
/// dropped: "café" becomes "cafe". Marks that make other letters, such as Japanese dakuten or
/// Indic vowel signs, and the Cyrillic short i (й), are kept.
fn without_accents(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut base = ' ';
    for ch in text.nfd() {
        let code = ch as u32;
        let accent = is_accent(code);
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
    let text: String = if text.is_ascii() {
        text.chars().filter(|ch| !ch.is_ascii_punctuation()).collect()
    } else {
        punctuation().replace_all(text, "").into_owned()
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

    /// Every step on every word, as before the steps were skipped when they change nothing.
    fn every_step(folding: Folding, text: &str) -> String {
        let plain = text.trim().to_lowercase();
        let mut out = if folding.accents { without_accents(&plain) } else { plain.clone() };
        if folding.chinese {
            out = out.chars().map(|ch| simplified().get(&ch).copied().unwrap_or(ch)).collect();
        }
        if folding.punctuation {
            out = without_punctuation(&out, false);
        }
        if out.trim().is_empty() { plain } else { out }
    }

    #[test]
    fn skipping_steps_changes_no_key() {
        let samples = [
            "apple", "Apple pie", "e-mail", "a  b", "a\tb", "café", "Ångström", "Øre", "й", "漢字", "汉字",
            "كِتَاب", "שָׁלוֹם", "が", "한국", "\u{212B}", "\u{F900}", "!!", "“word.”", "straße",
        ];
        for folding in [ALL, Folding { punctuation: true, accents: true, chinese: false }] {
            for sample in samples {
                let plain = sample.trim().to_lowercase();
                let key = folding.changed_word(&plain).unwrap_or_else(|| plain.clone());
                assert_eq!(key, every_step(folding, sample), "{sample}");
                assert_eq!(folding.word(sample), key, "{sample}");
            }
        }
        assert_eq!(ALL.changed_word("apple"), None);
        assert_eq!(ALL.changed_word("e-mail").as_deref(), Some("email"));
    }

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

        assert!(ALL.is_active() && !Folding::default().is_active());
        assert!(simplified().len() > 2000);
    }
}
