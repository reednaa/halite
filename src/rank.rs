use crate::Address;

/// Higher is better. Field order is significant for comparisons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Rank {
    pub total: u8,
    pub pairs: u8,
    pub ends: u8,
    pub leading: u8,
}

impl Rank {
    pub fn of(address: &Address) -> Self {
        Self::bytes(address)
    }

    fn bytes(bytes: &[u8]) -> Self {
        let mut rank = Self::default();
        let mut run = 0;
        for &byte in bytes {
            if byte == 0 {
                rank.total += 1;
                // Each previous byte in the current run forms one more pair.
                rank.pairs += run;
                run += 1;
            } else {
                run = 0;
            }
        }
        rank.leading = bytes.iter().take_while(|&&b| b == 0).count() as u8;
        rank.ends = (rank.leading + run).min(rank.total);
        rank
    }

    /// Bit 0 represents the leftmost byte. Each erosion by one bit
    /// counts the pairs at one more position of separation in a run.
    pub(crate) fn from_mask(mut bits: u32) -> Self {
        let total = bits.count_ones() as u8;
        let leading = bits.trailing_ones() as u8;
        let trailing = (bits << 12).leading_ones() as u8;
        let mut pairs = 0;
        while bits != 0 {
            bits &= bits >> 1;
            pairs += bits.count_ones() as u8;
        }
        Self {
            total,
            pairs,
            ends: (leading + trailing).min(total),
            leading,
        }
    }

    /// Lexicographic order packed into 23 bits. No tie-breaker can outweigh
    /// a single extra zero byte. 20 bytes give at most 190 connected pairs.
    pub fn score(self) -> u32 {
        (u32::from(self.total) << 18)
            | (u32::from(self.pairs) << 10)
            | (u32::from(self.ends) << 5)
            | u32::from(self.leading)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requested_order() {
        let examples = [
            "000000", "0000xx", "00xx00", "0x0x00", "000xxx", "xxx000", "0xx0x0", "00xxxx",
            "0xxxxx", "xx0xxx",
        ];
        for pair in examples.windows(2) {
            let rank =
                |s: &str| Rank::bytes(&s.bytes().map(|b| u8::from(b != b'0')).collect::<Vec<_>>());
            let (a, b) = (rank(pair[0]), rank(pair[1]));
            assert!(a > b && a.score() > b.score(), "{pair:?}: {a:?} vs {b:?}");
        }
    }

    #[test]
    fn whole_bytes_only() {
        let mut a = [0x0a; 20];
        a[1] = 0xa0;
        assert_eq!(Rank::of(&a), Rank::default());
        a[..3].fill(0);
        a[6..8].fill(0);
        a[19] = 0;
        assert_eq!(
            Rank::of(&a),
            Rank {
                total: 6,
                pairs: 4,
                ends: 4,
                leading: 3
            }
        );
        assert_eq!(
            Rank::of(&[0; 20]),
            Rank {
                total: 20,
                pairs: 190,
                ends: 20,
                leading: 20
            }
        );
    }
}
