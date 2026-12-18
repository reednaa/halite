//! Fixed address constraints in Ethereum byte order.
use crate::{Address, goal::Filter};
use anyhow::{Result, ensure};
use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AddressMask {
    mask: Address,
    value: Address,
}

impl AddressMask {
    /// Match addresses where address & mask == value.
    pub fn new(mask: Address, value: Address) -> Result<Self> {
        ensure!(
            (0..20).all(|i| value[i] & !mask[i] == 0),
            "value sets bits outside the address mask"
        );
        Ok(Self { mask, value })
    }

    pub fn prefix(text: &str) -> Result<Self> {
        Self::pattern(&crate::goal::normalized(text)?)
    }

    pub fn postfix(text: &str) -> Result<Self> {
        let digits = crate::goal::normalized(text)?;
        Self::pattern(&format!("{digits:?>40}"))
    }

    /// A left-aligned pattern with '?' for one unconstrained hex digit.
    pub fn pattern(text: &str) -> Result<Self> {
        let text = text
            .strip_prefix("0x")
            .or_else(|| text.strip_prefix("0X"))
            .unwrap_or(text);
        ensure!(
            (1..=40).contains(&text.len())
                && text.bytes().all(|c| c == b'?' || c.is_ascii_hexdigit()),
            "pattern must contain 1 to 40 hex digits or '?'"
        );
        let mut out = Self::default();
        for (i, c) in text.chars().enumerate() {
            if let Some(n) = c.to_digit(16) {
                let shift = 4 * (1 - i % 2);
                out.mask[i / 2] |= 15 << shift;
                out.value[i / 2] |= (n as u8) << shift;
            }
        }
        Ok(out)
    }

    /// Require exactly the low 14 permission bits of a Uniswap v4 hook.
    pub fn hook(flags: u16) -> Result<Self> {
        ensure!(flags <= 0x3fff, "hook flags must fit in 14 bits");
        let mut out = Self::default();
        out.mask[18..].copy_from_slice(&0x3fffu16.to_be_bytes());
        out.value[18..].copy_from_slice(&flags.to_be_bytes());
        Ok(out)
    }

    /// Combine compatible restrictions on the same address.
    pub fn and(self, other: Self) -> Result<Self> {
        self.intersection(other)
            .ok_or_else(|| anyhow::anyhow!("conflicting address constraints"))
    }

    fn intersection(mut self, other: Self) -> Option<Self> {
        for i in 0..20 {
            if (self.value[i] ^ other.value[i]) & self.mask[i] & other.mask[i] != 0 {
                return None;
            }
            self.mask[i] |= other.mask[i];
            self.value[i] |= other.value[i];
        }
        Some(self)
    }

    pub(crate) fn bits(&self) -> u32 {
        self.mask.iter().map(|v| v.count_ones()).sum()
    }

    pub(crate) fn matches(&self, address: &Address) -> bool {
        (0..20).all(|i| address[i] & self.mask[i] == self.value[i])
    }

    pub(crate) fn highlight(&self, out: &mut [bool; 40]) {
        for (pair, byte) in out.chunks_exact_mut(2).zip(self.mask) {
            pair[0] |= byte & 0xf0 != 0;
            pair[1] |= byte & 15 != 0;
        }
    }

    pub(crate) fn filter(&self) -> Filter {
        fn lanes(bytes: Address) -> [u64; 3] {
            let mut padded = [0; 24];
            padded[4..].copy_from_slice(&bytes);
            std::array::from_fn(|i| u64::from_le_bytes(padded[i * 8..][..8].try_into().unwrap()))
        }
        Filter {
            mask: lanes(self.mask),
            value: lanes(self.value),
        }
    }
}

// Inclusion-exclusion over at most eight targets, including nested masks.
pub(crate) fn probability(targets: &[AddressMask]) -> f64 {
    fn union(base: AddressMask, rest: &[AddressMask]) -> f64 {
        let mut p = 0.0;
        for (i, target) in rest.iter().enumerate() {
            if let Some(hit) = base.intersection(*target) {
                p += 2f64.powi(-(hit.bits() as i32)) - union(hit, &rest[i + 1..]);
            }
        }
        p
    }
    union(AddressMask::default(), targets)
}

impl fmt::Display for AddressMask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.mask.iter().any(|&m| !matches!(m, 0 | 15 | 240 | 255)) {
            return write!(
                f,
                "address & 0x{} == 0x{}",
                hex::encode(self.mask),
                hex::encode(self.value)
            );
        }
        let mut digits = String::new();
        for (mask, value) in self.mask.iter().zip(self.value) {
            for shift in [4, 0] {
                digits.push(if mask >> shift & 15 == 0 {
                    '?'
                } else {
                    char::from_digit(u32::from(value >> shift & 15), 16).unwrap()
                });
            }
        }
        f.write_str(digits.trim_end_matches('?'))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Goal;

    #[test]
    fn fixed_patterns_and_hook_bits() {
        let target = AddressMask::pattern("0Xa?C")
            .unwrap()
            .and(AddressMask::hook(0xc0).unwrap())
            .unwrap();
        let goal = Goal::any(vec![target]).unwrap();
        assert_eq!(goal.probability(), Some(2f64.powi(-22)));
        let mut address = [0; 20];
        address[..2].copy_from_slice(&[0xab, 0xcd]);
        address[18..].copy_from_slice(&[0xc0, 0xc0]);
        assert!(goal.matches(&address));
        assert_eq!(&goal.highlights(&address)[..4], &[true, false, true, false]);
        for bit in 0..16 {
            let mut changed = address;
            changed[19 - bit / 8] ^= 1 << (bit % 8);
            assert_eq!(goal.matches(&changed), bit >= 14);
        }
        assert!(target.and(AddressMask::postfix("0C0").unwrap()).is_ok());
        assert!(target.and(AddressMask::postfix("1").unwrap()).is_err());
    }

    #[test]
    fn overlapping_alternatives_count_once() {
        let a = AddressMask::prefix("a").unwrap();
        let b = AddressMask::pattern("?b").unwrap();
        let ab = a.and(b).unwrap();
        assert_eq!(probability(&[a, b, a, ab]), 31.0 / 256.0);
        assert_eq!(probability(&[ab; 8]), 1.0 / 256.0);
        assert!(Goal::any(vec![ab; 9]).is_err());
        assert!(Goal::any(vec![]).is_err());
        assert!(Goal::any(vec![AddressMask::default()]).is_err());
        assert!(AddressMask::new([0; 20], [1; 20]).is_err());
        assert!(AddressMask::hook(0x4000).is_err());
        for text in ["", "0x", "*", "a?g", "🐈", &"?".repeat(41)] {
            assert!(AddressMask::pattern(text).is_err());
        }
    }
}
