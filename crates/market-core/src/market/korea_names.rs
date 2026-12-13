//! The Korean names of the companies listed on KOSPI (`.KS`) and KOSDAQ (`.KQ`), so a search for
//! 삼성전자 finds `005930.KS`: Yahoo's own search answers English names only. `korea_names.tsv`
//! is one `symbol<TAB>name` line per company, taken from kr-company-registry (MIT, see
//! `NOTICE.md`), which publishes the Korea Exchange's list with DART's company names.

/// The bundled list: `(Yahoo symbol, Korean name)`, sorted by symbol.
fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    include_str!("korea_names.tsv")
        .lines()
        .filter_map(|line| line.split_once('\t'))
}

/// Whether `text` holds a Hangul syllable or letter, so it can only be a Korean name.
pub fn has_hangul(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}')
    })
}

/// A name as it is compared: without spaces, Latin letters in upper case ("sk하이닉스" finds
/// "SK하이닉스").
fn folded(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

/// The companies whose Korean name holds `query`, best first: the name itself, then names that
/// start with it, then names that contain it, the shorter name first within each. At most
/// `limit`.
pub fn matching(query: &str, limit: usize) -> Vec<(&'static str, &'static str)> {
    let wanted = folded(query);
    if wanted.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<(u8, usize, &'static str, &'static str)> = all()
        .filter_map(|(symbol, name)| {
            let name_folded = folded(name);
            let rank = if name_folded == wanted {
                0
            } else if name_folded.starts_with(&wanted) {
                1
            } else if name_folded.contains(&wanted) {
                2
            } else {
                return None;
            };
            Some((rank, name.chars().count(), symbol, name))
        })
        .collect();
    found.sort();
    found
        .into_iter()
        .take(limit)
        .map(|(_, _, symbol, name)| (symbol, name))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_korean_name_finds_its_listing_first() {
        assert_eq!(matching("삼성전자", 5)[0], ("005930.KS", "삼성전자"));
        assert_eq!(matching("sk하이닉스", 5)[0], ("000660.KS", "SK하이닉스"));
        // A part of a name finds every company that holds it, the name that starts with it first.
        let samsung = matching("삼성", 30);
        assert!(samsung.len() > 5);
        assert!(samsung.iter().all(|(_, name)| name.contains("삼성")));
        assert!(samsung[0].1.starts_with("삼성"));
    }

    #[test]
    fn every_line_is_a_korea_exchange_listing() {
        for (symbol, name) in all() {
            let (code, suffix) = symbol.split_once('.').expect(symbol);
            assert_eq!(code.len(), 6, "{symbol}");
            assert!(matches!(suffix, "KS" | "KQ"), "{symbol}");
            assert!(!name.trim().is_empty(), "{symbol}");
        }
        assert!(all().count() > 2000);
    }

    #[test]
    fn only_hangul_makes_a_korean_query() {
        assert!(has_hangul("삼성"));
        assert!(has_hangul("sk하이닉스"));
        assert!(has_hangul("ㅅㅅ"));
        assert!(!has_hangul("AAPL"));
        assert!(!has_hangul("005930"));
    }
}
