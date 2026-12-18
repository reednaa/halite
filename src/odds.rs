//! Search probabilities assuming uniformly distributed contract addresses.
//! All tail probabilities are accumulated directly, including very rare
//! cases where subtracting from 1 would lose every significant bit.

use crate::{Goal, Rank};
use std::{collections::BTreeMap, sync::OnceLock};

/// Probability of at least one occurrence in the 40-digit address.
/// Track the longest matching suffix so overlapping occurrences are
/// counted once, including patterns such as 0000 or ababa.
pub(crate) fn contains(pattern: &str) -> f64 {
    let letters = pattern.as_bytes();
    let n = letters.len();
    let mut transitions = vec![[0usize; 16]; n];
    for (k, row) in transitions.iter_mut().enumerate() {
        let mut suffix = letters[..k].to_vec();
        suffix.push(0);
        for (digit, &v) in b"0123456789abcdef".iter().enumerate() {
            suffix[k] = v;
            row[digit] = (0..=k + 1)
                .rev()
                .find(|&len| suffix.ends_with(&letters[..len]))
                .unwrap();
        }
    }
    let mut mass = vec![0.; n];
    mass[0] = 1.;
    let mut hit = 0.;
    for _ in 0..40 {
        let mut next = vec![0.; n];
        for (row, p) in transitions.iter().zip(&mass) {
            for &to in row {
                if to == n {
                    hit += p / 16.;
                } else {
                    next[to] += p / 16.;
                }
            }
        }
        mass = next;
    }
    hit
}

/// Probabilities per salt, including the cost of matching a required prefix.
/// Construct once per search, outside the mining loop.
pub struct ZeroOdds(Vec<(u32, f64)>);

impl ZeroOdds {
    pub fn for_goal(goal: &Goal) -> Option<Self> {
        goal.is_zeros()
            .then(|| Self::new(goal.ranked_prefix().unwrap()))
    }

    fn new(prefix: &str) -> Self {
        let prefix_chance = 16f64.powi(-(prefix.len() as i32));
        let fixed = prefix.len().div_ceil(2);
        let free = 20 - fixed;
        let mut mask = 0u32;
        for (i, byte) in prefix.as_bytes().chunks_exact(2).enumerate() {
            if byte == b"00" {
                mask |= 1 << i;
            }
        }
        let mut mass = BTreeMap::<u32, f64>::new();
        let mut add = |bits: u32, weight: f64| {
            // Count identical scores before weighting, so even the most
            // common scores require just one floating point addition.
            let mut scores: Vec<u32> = (0..1u32 << free)
                .map(|suffix| Rank::from_mask(bits | (suffix << fixed)).score())
                .collect();
            scores.sort_unstable();
            while let Some(&score) = scores.last() {
                let start = scores.partition_point(|&s| s < score);
                let count = scores.len() - start;
                let k = ((score >> 18) - bits.count_ones()) as i32;
                *mass.entry(score).or_default() += weight
                    * count as f64
                    * (1. / 256f64).powi(k)
                    * (255. / 256f64).powi(free as i32 - k);
                scores.truncate(start);
            }
        };
        if prefix.len() % 2 == 1 && prefix.ends_with('0') {
            // The low nibble of this byte is still free. Include both
            // layouts because the byte can join runs across the boundary.
            add(mask, 15. / 16.);
            add(mask | (1 << (fixed - 1)), 1. / 16.);
        } else {
            add(mask, 1.);
        }
        let mut tail = 0.;
        for p in mass.values_mut().rev() {
            tail += *p;
            *p = prefix_chance * tail.min(1.);
        }
        // Every matching address reaches the lowest possible score.
        // Avoid rounding drift when the chart shows the prefix alone.
        *mass.first_entry().unwrap().get_mut() = prefix_chance;
        Self(mass.into_iter().collect())
    }

    pub fn at_least(&self, n: u8) -> f64 {
        self.tail(u32::from(n) << 18)
    }

    pub fn better(&self, rank: Rank) -> f64 {
        self.tail(rank.score() + 1)
    }

    /// Probability of matching the prefix and reaching at least this score.
    pub fn tail(&self, min_score: u32) -> f64 {
        self.0
            .get(self.0.partition_point(|&(s, _)| s < min_score))
            .map_or(0., |x| x.1)
    }
}

fn table() -> &'static ZeroOdds {
    static ODDS: OnceLock<ZeroOdds> = OnceLock::new();
    ODDS.get_or_init(|| ZeroOdds::new(""))
}

/// Probability of at least `n` zero bytes, regardless of layout.
pub fn at_least(n: u8) -> f64 {
    table().at_least(n)
}

/// Probability of a strictly better zero-byte ranking in one trial.
pub fn better(rank: Rank) -> f64 {
    table().better(rank)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_layouts() {
        let prefix = "a".repeat(38);
        let mass = 16f64.powi(-38);
        for (suffix, zero) in [("", mass / 256.), ("0", mass / 256.), ("1", 0.)] {
            let odds = ZeroOdds::new(&format!("{prefix}{suffix}"));
            assert_eq!(odds.at_least(1), zero);
            assert_eq!(odds.tail(Rank::from_mask(1 << 19).score() + 1), 0.);
        }
        let all = ZeroOdds::new(&"0".repeat(40));
        assert_eq!(all.at_least(20), 2f64.powi(-160));
    }

    #[test]
    fn exact_inclusion() {
        let one = 1. - (15. / 16f64).powi(40);
        assert!((contains("a") - one).abs() < 1e-12);
        assert_eq!(contains(&"f".repeat(40)), 2f64.powi(-160));
        assert!(contains("aaaa") < contains("abcd"));
        assert_eq!(contains(&"0".repeat(39)), 31. * 2f64.powi(-160));
    }

    #[test]
    fn ranked_prefix_probabilities_match_exhaustive_suffixes() {
        // A partially constrained byte can connect the fixed run to a
        // trailing zero. Enumerate all free digits independently.
        for end in ["", "0", "a", "00", "0a0", "a0a", "0000"] {
            let prefix = format!("{}0000{end}", "ab".repeat(16));
            let goal = Goal::most_zeros(Some(&prefix)).unwrap();
            let odds = ZeroOdds::for_goal(&goal).unwrap();
            let digits = 40 - prefix.len();
            let mut scores = BTreeMap::<Rank, usize>::new();
            for n in 0..1u32 << (4 * digits) {
                let mut text = prefix.clone();
                if digits > 0 {
                    text.push_str(&format!("{n:0digits$x}"));
                }
                let bytes = hex::decode(text).unwrap().try_into().unwrap();
                *scores.entry(Rank::of(&bytes)).or_default() += 1;
            }
            let chance = |n: usize| n as f64 * 2f64.powi(-160);
            for n in 0..=5 {
                let count = scores
                    .iter()
                    .filter(|(r, _)| r.total >= n)
                    .map(|(_, c)| *c)
                    .sum();
                assert_eq!(odds.at_least(n), chance(count), "{prefix} n={n}");
            }
            let mut higher = 0;
            for (&rank, &count) in scores.iter().rev() {
                assert_eq!(odds.better(rank), chance(higher), "{prefix} {rank:?}");
                higher += count;
                assert_eq!(odds.tail(rank.score()), chance(higher), "{prefix} {rank:?}");
            }
        }
    }
    #[test]
    fn exhaustive_layouts() {
        for bits in 0..1u32 << 20 {
            let address = core::array::from_fn(|i| u8::from(bits & (1 << i) == 0));
            let actual = Rank::of(&address);
            assert_eq!(actual, Rank::from_mask(bits));
            assert_eq!(actual.score() >> 18, bits.count_ones());
        }
        assert!((at_least(0) - 1.).abs() < 1e-12);
        assert!((at_least(1) - (1. - (255. / 256f64).powi(20))).abs() < 1e-12);
        assert_eq!(at_least(20), 2f64.powi(-160));
        assert_eq!(better(Rank::of(&[0; 20])), 0.);
        assert_eq!(better(Rank::default()), at_least(1));
    }
}
