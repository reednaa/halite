//! Search probabilities assuming uniformly distributed CREATE2 addresses.
//! All tail probabilities are accumulated directly, including very rare
//! cases where subtracting from 1 would lose every significant bit.

use crate::Rank;
use std::sync::OnceLock;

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

/// Per-salt probabilities including the cost of matching a ranked prefix.
pub struct RankOdds(Vec<(u32, f64)>);

impl RankOdds {
    pub fn for_goal(goal: &crate::Goal) -> Option<Self> {
        goal.is_zeros()
            .then(|| Self::build(goal.ranked_prefix().unwrap()))
    }

    fn build(prefix: &str) -> Self {
        let fixed = prefix
            .as_bytes()
            .chunks_exact(2)
            .enumerate()
            .fold(0u32, |mask, (i, pair)| {
                mask | (u32::from(pair == b"00") << i)
            });
        let free = 20 - prefix.len().div_ceil(2);
        let prefix_mass = 16f64.powi(-(prefix.len() as i32));
        // A trailing high nibble of zero gives the partial byte a 1/16 chance.
        let partial = prefix.len() % 2 == 1 && prefix.ends_with('0');
        let mut layouts = Vec::with_capacity(1 << (free + usize::from(partial)));
        for count in 0..=usize::from(partial) {
            let (mask, mass) = match (partial, count) {
                (true, 1) => (fixed | (1 << (prefix.len() / 2)), prefix_mass / 16.),
                (true, _) => (fixed, prefix_mass * 15. / 16.),
                _ => (fixed, prefix_mass),
            };
            let weights: Vec<_> = (0..=free)
                .map(|k| {
                    mass * (1. / 256f64).powi(k as i32) * (255. / 256f64).powi((free - k) as i32)
                })
                .collect();
            for bits in 0..1u32 << free {
                let rank = Rank::from_mask(mask | (bits << (20 - free)));
                layouts.push((rank.score(), weights[bits.count_ones() as usize]));
            }
        }
        layouts.sort_unstable_by_key(|x| x.0);
        let mut dist = Vec::new();
        let mut tail = 0.;
        for group in layouts.chunk_by(|a, b| a.0 == b.0).rev() {
            tail += group.iter().map(|x| x.1).sum::<f64>();
            dist.push((group[0].0, tail.min(prefix_mass)));
        }
        dist.last_mut().unwrap().1 = prefix_mass;
        dist.reverse();
        Self(dist)
    }

    /// Probability of matching the prefix and reaching at least this score.
    pub fn tail(&self, score: u32) -> f64 {
        self.0
            .get(self.0.partition_point(|&(s, _)| s < score))
            .map_or(0., |x| x.1)
    }

    pub fn at_least(&self, n: u8) -> f64 {
        self.tail(u32::from(n) << 18)
    }
}

fn table() -> &'static RankOdds {
    static ODDS: OnceLock<RankOdds> = OnceLock::new();
    ODDS.get_or_init(|| RankOdds::build(""))
}

/// Probability of at least `n` zero bytes, regardless of layout.
pub fn at_least(n: u8) -> f64 {
    table().at_least(n)
}

/// Probability of a strictly better zero-byte ranking in one trial.
pub fn better(rank: Rank) -> f64 {
    table().tail(rank.score() + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn prefix_layouts() {
        let prefix = "a".repeat(38);
        let mass = 16f64.powi(-38);
        for (suffix, zero) in [("", mass / 256.), ("0", mass / 256.), ("1", 0.)] {
            let odds = RankOdds::build(&format!("{prefix}{suffix}"));
            assert_eq!(odds.at_least(1), zero);
            assert_eq!(odds.tail(Rank::from_mask(1 << 19).score() + 1), 0.);
        }
        let all = RankOdds::build(&"0".repeat(40));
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
