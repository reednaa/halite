use crate::{Address, AddressMask};
use anyhow::{Result, ensure};
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Goal(Kind);

#[derive(Clone, Debug, PartialEq, Eq)]
enum Kind {
    Ranked { prefix: String, leading: bool },
    Ends { prefix: String, postfix: String },
    Contains(String),
    Any(Vec<AddressMask>),
}

/// Mask and value in little-endian Keccak output lanes 1, 2, 3.
/// The low half of lane 1 precedes the address and is always ignored.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Filter {
    pub mask: [u64; 3],
    pub value: [u64; 3],
}

impl Filter {
    pub(crate) fn put(&mut self, start: usize, text: &str) -> Result<()> {
        for (i, c) in text.chars().enumerate() {
            let digit = u64::from(c.to_digit(16).unwrap());
            let nibble = start + i + 8;
            let lane = nibble / 16;
            // Ethereum prints the high nibble of each byte first.
            let shift = ((nibble % 16) ^ 1) * 4;
            let mask = 15 << shift;
            let value = digit << shift;
            ensure!(
                self.mask[lane] & mask == 0 || self.value[lane] & mask == value,
                "prefix and postfix require different digits at address position {}",
                start + i + 1
            );
            self.mask[lane] |= mask;
            self.value[lane] |= value;
        }
        Ok(())
    }
}

pub(crate) fn normalized(text: &str) -> Result<String> {
    let text = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    ensure!(
        (1..=40).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_hexdigit()),
        "a pattern must be 1 to 40 hex digits (optionally prefixed with 0x)"
    );
    Ok(text.to_ascii_lowercase())
}

impl Default for Goal {
    fn default() -> Self {
        Self(Kind::Ranked {
            prefix: String::new(),
            leading: false,
        })
    }
}

impl Goal {
    pub fn most_zeros(prefix: Option<&str>) -> Result<Self> {
        Self::ranked(prefix, false)
    }

    pub fn most_leading_zeros(prefix: Option<&str>) -> Result<Self> {
        Self::ranked(prefix, true)
    }

    fn ranked(prefix: Option<&str>, leading: bool) -> Result<Self> {
        let prefix = prefix.map(normalized).transpose()?.unwrap_or_default();
        Ok(Self(Kind::Ranked { prefix, leading }))
    }

    pub fn ranked_prefix(&self) -> Option<&str> {
        match &self.0 {
            Kind::Ranked { prefix, .. } => Some(prefix),
            _ => None,
        }
    }

    pub fn is_ranked(&self) -> bool {
        self.ranked_prefix().is_some()
    }

    pub fn is_leading(&self) -> bool {
        matches!(self.0, Kind::Ranked { leading: true, .. })
    }

    /// Count consecutive hex zeros immediately after the required prefix.
    pub fn zero_run(&self, address: &Address) -> u32 {
        let start = self.ranked_prefix().unwrap_or_default().len();
        (start..40)
            .take_while(|&i| {
                let byte = address[i / 2];
                if i % 2 == 0 {
                    byte >> 4 == 0
                } else {
                    byte & 15 == 0
                }
            })
            .count() as u32
    }

    pub fn score(&self, address: &Address) -> u32 {
        if self.is_leading() {
            self.zero_run(address)
        } else if self.is_zeros() {
            crate::Rank::of(address).score()
        } else {
            0
        }
    }

    pub fn ends(prefix: Option<&str>, postfix: Option<&str>) -> Result<Self> {
        ensure!(
            prefix.is_some() || postfix.is_some(),
            "provide a prefix or postfix"
        );
        let prefix = prefix.map(normalized).transpose()?.unwrap_or_default();
        let postfix = postfix.map(normalized).transpose()?.unwrap_or_default();
        // Reject contradictory overlaps up front, including partial nibbles.
        let mut f = Filter::default();
        f.put(0, &prefix)?;
        f.put(40 - postfix.len(), &postfix)?;
        Ok(Self(Kind::Ends { prefix, postfix }))
    }

    /// Match any of one to eight fixed address masks in a single search.
    pub fn any(targets: Vec<AddressMask>) -> Result<Self> {
        ensure!(
            (1..=8).contains(&targets.len()),
            "provide one to eight targets"
        );
        ensure!(
            targets.iter().all(|m| m.bits() > 0),
            "each target must constrain at least one bit"
        );
        Ok(Self(Kind::Any(targets)))
    }

    pub fn contains(text: &str) -> Result<Self> {
        Ok(Self(Kind::Contains(normalized(text)?)))
    }

    pub fn is_zeros(&self) -> bool {
        matches!(&self.0, Kind::Ranked { leading: false, .. })
    }

    /// Per-salt probability of a pattern hit. Ranking has no fixed target.
    pub fn probability(&self) -> Option<f64> {
        match &self.0 {
            Kind::Ranked { .. } => None,
            Kind::Ends { prefix, postfix } => {
                Some(16f64.powi(-((prefix.len() + postfix.len()).min(40) as i32)))
            }
            Kind::Any(targets) => Some(crate::goal_mask::probability(targets)),
            Kind::Contains(s) => Some(crate::odds::contains(s)),
        }
    }

    /// Hex positions to emphasize in the display.
    pub fn highlights(&self, address: &Address) -> [bool; 40] {
        let mut out = [false; 40];
        match &self.0 {
            Kind::Ranked { prefix, leading } => {
                out[..prefix.len()].fill(true);
                if *leading {
                    out[prefix.len()..prefix.len() + self.zero_run(address) as usize].fill(true);
                    return out;
                }
                for (i, &v) in address.iter().enumerate() {
                    if v == 0 {
                        out[2 * i..2 * i + 2].fill(true);
                    }
                }
            }
            Kind::Ends { prefix, postfix } => {
                out[..prefix.len()].fill(true);
                out[40 - postfix.len()..].fill(true);
            }
            Kind::Any(targets) => {
                for target in targets.iter().filter(|t| t.matches(address)) {
                    target.highlight(&mut out);
                }
            }
            Kind::Contains(s) => {
                for (i, w) in hex::encode(address).as_bytes().windows(s.len()).enumerate() {
                    if s.as_bytes() == w {
                        out[i..i + s.len()].fill(true);
                    }
                }
            }
        }
        out
    }

    /// Slow check on independently recomputed results.
    pub fn matches(&self, address: &Address) -> bool {
        let text = hex::encode(address);
        match &self.0 {
            Kind::Ranked { prefix, .. } => text.starts_with(prefix),
            Kind::Ends { prefix, postfix } => text.starts_with(prefix) && text.ends_with(postfix),
            Kind::Any(targets) => targets.iter().any(|m| m.matches(address)),
            Kind::Contains(pattern) => text.contains(pattern),
        }
    }

    pub(crate) fn inclusion(&self) -> Option<&str> {
        match &self.0 {
            Kind::Contains(pattern) => Some(pattern),
            _ => None,
        }
    }

    pub(crate) fn filters(&self) -> Vec<Filter> {
        match &self.0 {
            Kind::Ranked { prefix, .. } => {
                if prefix.is_empty() {
                    return vec![];
                }
                let mut f = Filter::default();
                f.put(0, prefix).unwrap();
                vec![f]
            }
            Kind::Ends { prefix, postfix } => {
                let mut f = Filter::default();
                f.put(0, prefix).unwrap();
                f.put(40 - postfix.len(), postfix).unwrap();
                vec![f]
            }
            Kind::Any(targets) => targets.iter().map(AddressMask::filter).collect(),
            Kind::Contains(pattern) => (0..=40 - pattern.len())
                .map(|start| {
                    let mut f = Filter::default();
                    f.put(start, pattern).unwrap();
                    f
                })
                .collect(),
        }
    }
}

impl fmt::Display for Goal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Kind::Ranked { prefix, leading } => {
                if !prefix.is_empty() {
                    write!(f, "prefix {prefix} + ")?;
                }
                f.write_str(if *leading {
                    "most leading zero digits"
                } else {
                    "most zero bytes"
                })
            }
            Kind::Any(targets) => {
                for (i, target) in targets.iter().enumerate() {
                    if i > 0 {
                        f.write_str(" or ")?;
                    }
                    write!(f, "{target}")?;
                }
                Ok(())
            }
            Kind::Contains(pattern) => write!(f, "contains {pattern}"),
            Kind::Ends { prefix, postfix } => {
                if postfix.is_empty() {
                    write!(f, "prefix {prefix}")
                } else if prefix.is_empty() {
                    write!(f, "postfix {postfix}")
                } else {
                    write!(f, "prefix {prefix} + postfix {postfix}")
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_validation() {
        for text in ["", "0x", "gh", "🍊", &"a".repeat(41)] {
            assert!(Goal::ends(Some(text), None).is_err());
            assert!(Goal::contains(text).is_err());
        }
        assert!(Goal::ends(Some(&"a".repeat(39)), Some("bf")).is_err());
        assert!(Goal::ends(Some(&"a".repeat(39)), Some("af")).is_ok());
        assert!(
            Goal::ends(Some("0XAbA"), Some("bAb"))
                .unwrap()
                .matches(&[0xab; 20])
        );
        assert!(Goal::contains("bABa").unwrap().matches(&[0xab; 20]));
    }

    #[test]
    fn filters_cover_every_nibble_offset() {
        let address: Address = core::array::from_fn(|i| (i as u8).wrapping_mul(79));
        let text = hex::encode(address);
        let mut padded = [0x77; 24];
        padded[4..].copy_from_slice(&address);
        let lanes: [u64; 3] = core::array::from_fn(|i| {
            u64::from_le_bytes(padded[i * 8..i * 8 + 8].try_into().unwrap())
        });
        let check = |goal: Goal| {
            let found = goal
                .filters()
                .iter()
                .any(|filter| (0..3).all(|i| lanes[i] & filter.mask[i] == filter.value[i]));
            assert_eq!(found, goal.matches(&address), "{goal}");
        };
        for n in 1..=40 {
            check(Goal::ends(Some(&text[..n]), Some(&text[40 - n..])).unwrap());
            check(Goal::ends(None, Some(&"f".repeat(n))).unwrap());
            for start in 0..=40 - n {
                check(Goal::contains(&text[start..start + n]).unwrap());
            }
        }
    }
}
