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

/// Enumerate the 2^20 ways to position zero bytes once, then retain just
/// the distinct scores with their weighted upper-tail probabilities.
fn table() -> &'static [(u32, f64)] {
    static ODDS: OnceLock<Vec<(u32, f64)>> = OnceLock::new();
    ODDS.get_or_init(|| {
        let mut scores: Vec<u32> = (0..1u32 << 20)
            .map(|bits| Rank::from_mask(bits).score())
            .collect();
        scores.sort_unstable();
        let mut dist = Vec::new();
        let mut tail = 0.;
        while let Some(&score) = scores.last() {
            let start = scores.partition_point(|&s| s < score);
            let count = scores.len() - start;
            let k = (score >> 18) as i32;
            tail += count as f64 * (1. / 256f64).powi(k) * (255. / 256f64).powi(20 - k);
            dist.push((score, tail.min(1.)));
            scores.truncate(start);
        }
        dist.reverse();
        dist
    })
}

/// Probability of at least `n` zero bytes, regardless of layout.
pub fn at_least(n: u8) -> f64 {
    tail(u32::from(n) << 18)
}

/// Probability of a strictly better zero-byte ranking in one trial.
pub fn better(rank: Rank) -> f64 {
    tail(rank.score() + 1)
}

fn tail(min_score: u32) -> f64 {
    let t = table();
    t.get(t.partition_point(|&(s, _)| s < min_score))
        .map_or(0., |x| x.1)
}

#[cfg(test)]
mod tests {
    use super::*;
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
