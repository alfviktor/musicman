//! A compact, pre-folded index for searching a local library as the listener types.
use crate::library::{Track, fold};

fn words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in fold(text).chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.is_empty() && !out.ends_with(' ') {
            out.push(' ');
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

pub struct Entry(Box<str>);

impl Entry {
    pub fn new(t: &Track) -> Self {
        let artist = words(&t.artist);
        let mut fields = words(&t.title);
        fields.push('\0');
        fields.push_str(&artist);
        fields.push('\0');
        fields.push_str(&words(&t.album));
        fields.push('\0');
        fields.extend(
            artist
                .split_whitespace()
                .filter(|word| !matches!(*word, "the" | "and" | "feat"))
                .filter_map(|word| word.chars().next()),
        );
        Self(fields.into_boxed_str())
    }
}

pub struct Query {
    phrase: String,
    tokens: Vec<String>,
    compact: String,
}

impl Query {
    pub fn new(text: &str) -> Option<Self> {
        let normalized = words(text);
        let tokens: Vec<_> = normalized
            .split_whitespace()
            .take(12)
            .map(str::to_owned)
            .collect();
        if tokens.is_empty() {
            return None;
        }
        Some(Self {
            phrase: tokens.join(" "),
            compact: tokens.concat(),
            tokens,
        })
    }

    pub fn score(&self, entry: &Entry) -> Option<i32> {
        // Normalization removes control characters, so even an empty field has an unambiguous boundary.
        let mut parts = entry.0.split('\0');
        let [title, artist, album, artist_initials] =
            std::array::from_fn(|_| parts.next().unwrap_or_default());
        let initials = self.compact.len() >= 2 && self.compact == artist_initials;
        let mut score = if initials { 240 } else { 0 };
        if title == self.phrase {
            score += 520
        } else if title.starts_with(&self.phrase) {
            score += 105
        }
        if artist == self.phrase {
            score += 290
        } else if artist.starts_with(&self.phrase) {
            score += 60
        }
        if album == self.phrase {
            score += 190
        } else if album.starts_with(&self.phrase) {
            score += 35
        }
        for token in &self.tokens {
            let mut best = if initials { 65 } else { 0 };
            for (field, weight) in [title, artist, album].into_iter().zip([12, 9, 4]) {
                for (at, word) in field.split_ascii_whitespace().enumerate() {
                    let quality = token_quality(token, word);
                    if quality != 0 {
                        let entire_field = if word.len() == field.len() { 18 } else { 0 };
                        let first_word = if at == 0 { 4 } else { 0 };
                        best = best.max(quality + weight + entire_field + first_word)
                    }
                    if quality == 100 {
                        break;
                    }
                }
            }
            if best == 0 {
                return None;
            }
            score += best;
        }
        Some(score)
    }
}

fn token_quality(needle: &str, word: &str) -> i32 {
    if needle == word {
        return 100;
    }
    if word.starts_with(needle) {
        return 83;
    }
    if needle.len() < 3 {
        return 0;
    }
    if needle.len() >= 4 && word.contains(needle) {
        return 64;
    }
    let a = needle.as_bytes();
    let b = word.as_bytes();
    if a.len() < 4 || a.len() > 48 || !needle.is_ascii() || !word.is_ascii() {
        return 0;
    }
    let edits = if a.len() >= 7 { 2 } else { 1 };
    if a.len().abs_diff(b.len()) <= edits && within_edits(a, b, edits) {
        return 54;
    }
    // A tightly abbreviated word such as "plstkmn". Require both ends and a bounded gap.
    if a.len() >= 4
        && b.len() > a.len()
        && b.len() <= a.len() + 3
        && a.first() == b.first()
        && a.last() == b.last()
    {
        let mut letters = b.iter();
        if a.iter().all(|ch| letters.any(|c| c == ch)) {
            return 39;
        }
    }
    0
}

// Only branch at a mismatch. The edit budget is at most two, independent of library size.
fn within_edits(mut a: &[u8], mut b: &[u8], remaining: usize) -> bool {
    if a.len().abs_diff(b.len()) > remaining {
        return false;
    }
    while !a.is_empty() && !b.is_empty() && a[0] == b[0] {
        a = &a[1..];
        b = &b[1..];
    }
    if a.is_empty() || b.is_empty() {
        return a.len() + b.len() <= remaining;
    }
    if remaining == 0 {
        return false;
    }
    let k = remaining - 1;
    (a.len() > 1
        && b.len() > 1
        && a[0] == b[1]
        && a[1] == b[0]
        && within_edits(&a[2..], &b[2..], k))
        || within_edits(&a[1..], &b[1..], k)
        || within_edits(&a[1..], b, k)
        || within_edits(a, &b[1..], k)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn entry(title: &str, artist: &str, album: &str) -> Entry {
        let mut t = Track::loose("x");
        t.title = title.into();
        t.artist = artist.into();
        t.album = album.into();
        Entry::new(&t)
    }
    #[test]
    fn searches_across_fields_with_typos_accents_abbreviations_and_word_order() {
        let m = entry("Between Worlds", "Metrik", "Between Worlds EP");
        for query in ["metirk", "betwen wrlds", "worlds metirk", "métrik betw"] {
            assert!(Query::new(query).unwrap().score(&m).is_some(), "{query}");
        }
        assert!(
            Query::new("mf")
                .unwrap()
                .score(&entry("Magnetic Eyes", "Matrix & Futurebound", ""))
                .is_some()
        );
        assert!(
            Query::new("incpetion zimer hans")
                .unwrap()
                .score(&entry("Time", "Hans Zimmer", "Inception"))
                .is_some()
        );
        assert!(
            Query::new("plstkmn")
                .unwrap()
                .score(&entry("Pakard", "Plastikman", ""))
                .is_some()
        );
        let q = Query::new("time").unwrap();
        assert!(
            q.score(&entry("Time", "Hans Zimmer", "")).unwrap()
                > q.score(&entry("In Time", "Artist", "")).unwrap()
        );
        assert!(q.score(&m).is_none());
        assert!(Query::new(" / ").is_none());
    }
}
