//! When does one address imitate another?
//!
//! Wallets and explorers shorten addresses to their first and last few characters ("34Bp…s7SM"), and people
//! check those. Poisoners generate addresses until the start and end match a real one. A Solana address
//! has 58 possible characters per position, so a 3 + 3 match by chance happens about once in 38 billion
//! pairs: a match this close is not an accident.

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Some characters at both ends match. Easy to confuse in a quick look.
    Close,
    /// The first 4 and last 4 match: it looks the same as the real one in most wallets and explorers.
    Identical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Match {
    pub level: Level,
    pub prefix: usize,
    pub suffix: usize,
}

impl Match {
    pub fn describe(&self) -> String {
        match self.level {
            Level::Identical => format!(
                "looks the same in most wallets: the first {} and last {} characters match",
                self.prefix, self.suffix
            ),
            Level::Close => format!(
                "the first {} and last {} characters match",
                self.prefix, self.suffix
            ),
        }
    }
}

/// Characters two different addresses share at the start and at the end.
pub fn shared(a: &str, b: &str) -> (usize, usize) {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let prefix = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let room = a.len().min(b.len()) - prefix;
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
        .min(room);
    (prefix, suffix)
}

/// Some(match) when `candidate` imitates `real`.
pub fn imitates(candidate: &str, real: &str) -> Option<Match> {
    if candidate == real {
        return None;
    }
    let (prefix, suffix) = shared(candidate, real);
    let level = if prefix >= 4 && suffix >= 4 {
        Level::Identical
    } else if (prefix >= 3 && suffix >= 3) || prefix >= 6 || suffix >= 6 {
        Level::Close
    } else {
        return None;
    };
    Some(Match {
        level,
        prefix,
        suffix,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const REAL: &str = "34BpRUwzYHMiAfTL3yX4UfmJgLb3goqqwNMeaLtws7SM";

    #[test]
    fn real_poisoning_pair_looks_identical() {
        let found = imitates("34BpqRA1e29G229yLPfuii5SpwGrjmdDS9fKhFzJs7SM", REAL).unwrap();
        assert_eq!(
            (found.level, found.prefix, found.suffix),
            (Level::Identical, 4, 4)
        );
    }

    #[test]
    fn three_at_the_end_is_close() {
        let found = imitates("34BpBdRTDFGFijHEJMPwkqjdCvcdAnJ2QW33pwNUF7SM", REAL).unwrap();
        assert_eq!(
            (found.level, found.prefix, found.suffix),
            (Level::Close, 4, 3)
        );
    }

    #[test]
    fn unrelated_and_same_addresses_are_not_lookalikes() {
        assert_eq!(
            imitates("3NqwXs6NfzdizaYTfVSj97xZ9DPSJVGsZhLS4G6xNJzs", REAL),
            None
        );
        assert_eq!(imitates(REAL, REAL), None);
        assert_eq!(
            imitates("34Bxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", REAL),
            None
        );
    }

    #[test]
    fn long_match_at_one_end_counts() {
        assert_eq!(
            imitates("34BpRUxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx", REAL)
                .unwrap()
                .level,
            Level::Close
        );
    }

    #[test]
    fn prefix_and_suffix_never_overlap() {
        assert_eq!(shared("abcab", "abcXab"), (3, 2));
        assert_eq!(shared("aaaa", "aaaaa"), (4, 0));
    }
}
