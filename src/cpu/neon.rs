//! Interleave three NEON pairs with two scalar Keccak states.

use crate::keccak::{RC, counter_rotations};
use std::arch::aarch64::*;

pub(super) type Pair = [uint64x2_t; 3];
pub(super) const WIDTH: usize = 8;

// All generated kernels overlap the same vector and scalar streams.
// Keep their register clobbers in one place.
macro_rules! run_kernel {
    ($block:expr, $ty:ty, $file:literal $(, $field:ident)*) => {
        std::arch::asm!(
            include_str!(concat!(env!("OUT_DIR"), $file)),
            rc = const std::mem::offset_of!($ty, constants),
            scratch = const std::mem::offset_of!($ty, scratch),
            $($field = const std::mem::offset_of!($ty, $field),)*
            in("x28") $block as *mut $ty,
            out("x0") _, out("x1") _, out("x2") _, out("x3") _,
            out("x4") _, out("x5") _, out("x6") _, out("x7") _,
            out("x8") _, out("x9") _, out("x10") _, out("x11") _,
            out("x12") _, out("x13") _, out("x14") _, out("x15") _,
            out("x16") _, out("x17") _,
            out("x20") _, out("x21") _, out("x22") _, out("x23") _,
            out("x24") _, out("x25") _, out("x26") _, out("x27") _,
            out("x30") _,
            out("v0") _, out("v1") _, out("v2") _, out("v3") _,
            out("v4") _, out("v5") _, out("v6") _, out("v7") _,
            out("v8") _, out("v9") _, out("v10") _, out("v11") _,
            out("v12") _, out("v13") _, out("v14") _, out("v15") _,
            out("v16") _, out("v17") _, out("v18") _, out("v19") _,
            out("v20") _, out("v21") _, out("v22") _, out("v23") _,
            out("v24") _, out("v25") _, out("v26") _, out("v27") _,
            out("v28") _, out("v29") _, out("v30") _, out("v31") _,
            options(nostack, preserves_flags),
        )
    };
}
pub(super) use run_kernel;

// One pointer for all assembly operands leaves the remaining integer
// registers available to the scalar hash. Each row of output contains
// lanes 1..3 from a pair. The two scalar hashes share the final row.
#[repr(C, align(16))]
pub(super) struct Block {
    base: [[u64; 2]; 25],
    constants: [[u64; 2]; 24],
    input: [u64; WIDTH],
    scratch: [u64; 4],
    output: [Pair; 4],
}

impl Block {
    pub(super) fn new(mut lanes: [u64; 25]) -> Self {
        // Undo rotation for the counter-dependent lanes. One XAR can
        // then incorporate the counter and rotate the result.
        for (j, r) in counter_rotations() {
            lanes[j] = lanes[j].rotate_right(r);
        }
        Self {
            base: lanes.map(|v| [v; 2]),
            constants: RC.map(|v| [v; 2]),
            input: [0; WIDTH],
            scratch: [0; 4],
            // SAFETY: NEON is enabled.
            output: [[unsafe { vdupq_n_u64(0) }; 3]; 4],
        }
    }

    // Inlining duplicates the whole generated kernel when the compiler
    // specialises the search loop for different filters.
    #[inline(never)]
    pub(super) fn hash(&mut self, low: u32) -> &[Pair; 4] {
        // The caller discards padded results at the end of a batch.
        for i in 0..WIDTH {
            self.input[i] = u64::from(low.wrapping_add(i as u32).swap_bytes()) << 8;
        }
        // SAFETY: this module requires SHA-3 and NEON. build.rs emits only
        // straight-line code using x28 as the pointer to this exclusive
        // block. It reads the base, constants and inputs and writes within
        // scratch and output. It restores x19, never uses x18, x29 or sp,
        // and all remaining registers it modifies are declared below.
        unsafe { run_kernel!(self, Block, "/eight.s", input, output) };
        &self.output
    }
}

#[inline(always)]
pub(super) fn unpack(pair: Pair) -> [[u64; 3]; 2] {
    // SAFETY: both lane indices are in bounds.
    unsafe {
        [
            pair.map(|x| vgetq_lane_u64::<0>(x)),
            pair.map(|x| vgetq_lane_u64::<1>(x)),
        ]
    }
}

#[inline(always)]
pub(super) fn any_match(pairs: &[Pair; 4], lane: usize, mask: u64, value: u64) -> bool {
    // SAFETY: NEON is enabled. Each comparison produces all ones or all
    // zeros in each 64-bit half, so a byte maximum detects either match.
    unsafe {
        let mask = vdupq_n_u64(mask);
        let value = vdupq_n_u64(value);
        let [a, b, c, d] = pairs.map(|p| vceqq_u64(vandq_u64(p[lane], mask), value));
        let hits = vorrq_u64(vorrq_u64(a, b), vorrq_u64(c, d));
        vmaxvq_u8(vreinterpretq_u8_u64(hits)) != 0
    }
}

/// Reject the whole block if even the sum over all eight addresses falls
/// short. Each byte contributes at most one, so the sum fits in a byte.
#[inline(always)]
pub(super) fn zeros(pairs: &[Pair; 4]) -> u8 {
    // SAFETY: NEON is enabled. True comparisons are 0xff, so the
    // horizontal sum is the negated count modulo 256.
    unsafe {
        let eq = |v| vceqzq_u8(vreinterpretq_u8_u64(v));
        let [w, x, y, z] = pairs.map(|[a, b, c]| {
            let skip = vorrq_u64(a, vdupq_n_u64(0xffff_ffff));
            vaddq_u8(eq(skip), vaddq_u8(eq(b), eq(c)))
        });
        vaddvq_u8(vaddq_u8(vaddq_u8(w, x), vaddq_u8(y, z))).wrapping_neg()
    }
}

/// A match at any nibble position must contain one of two whole byte
/// pairs. Check even and odd byte offsets, including lane boundaries.
#[inline(always)]
pub(super) fn possible([a, b, c]: Pair, words: [u16; 2]) -> bool {
    // SAFETY: NEON is enabled. Extra bytes before the address and at the
    // last boundary can only give false positives, checked by the full mask.
    unsafe {
        let [even, odd] = words.map(|w| vdupq_n_u16(w));
        let check = |x| {
            let x = vreinterpretq_u16_u64(x);
            vorrq_u16(vceqq_u16(x, even), vceqq_u16(x, odd))
        };
        let lane = |x, y| {
            let shifted = vsriq_n_u64::<8>(vshlq_n_u64::<56>(y), x);
            vorrq_u16(check(x), check(shifted))
        };
        vmaxvq_u16(vorrq_u16(lane(a, b), vorrq_u16(lane(b, c), lane(c, a)))) != 0
    }
}

/// A one to four digit pattern occupies at most three bytes, even at an
/// odd digit offset. Test both alignments at each byte in parallel.
#[derive(Clone, Copy)]
pub(super) struct Short {
    value: [u8; 2],
    mask: [u8; 2],
    last: [u64; 2],
}

impl Short {
    pub(super) fn new(text: &str) -> Self {
        let len = text.len();
        debug_assert!((1..=4).contains(&len));
        let shift = 4 * (4 - len);
        let value = u16::from_str_radix(text, 16).unwrap() << shift;
        Self {
            value: value.to_be_bytes(),
            mask: (u16::MAX << shift).to_be_bytes(),
            // Exclude positions whose match would overrun the last lane.
            last: [
                u64::MAX >> (8 * ((len - 1) / 2)),
                u64::MAX >> (8 * (len / 2)),
            ],
        }
    }

    #[inline(always)]
    pub(super) fn matches(&self, [a, b, c]: Pair) -> [bool; 2] {
        // SAFETY: NEON is enabled. Each 64-bit half is one candidate.
        // The shifts bring in bytes from that address's next lane.
        unsafe {
            let odd = |x, y| vsriq_n_u8::<4>(vshlq_n_u8::<4>(x), y);
            let test = |x, i: usize| {
                vceqq_u8(
                    vandq_u8(x, vdupq_n_u8(self.mask[i])),
                    vdupq_n_u8(self.value[i]),
                )
            };
            let lane = |x, y| {
                let cur = vreinterpretq_u8_u64(x);
                let next = vreinterpretq_u8_u64(vsriq_n_u64::<8>(vshlq_n_u64::<56>(y), x));
                let mut even_hit = test(cur, 0);
                let mut odd_hit = test(odd(cur, next), 0);
                if self.mask[1] != 0 {
                    let third = vreinterpretq_u8_u64(vsriq_n_u64::<16>(vshlq_n_u64::<48>(y), x));
                    even_hit = vandq_u8(even_hit, test(next, 1));
                    odd_hit = vandq_u8(odd_hit, test(odd(next, third), 1));
                }
                [
                    vreinterpretq_u64_u8(even_hit),
                    vreinterpretq_u64_u8(odd_hit),
                ]
            };
            let [a0, a1] = lane(a, b);
            let [b0, b1] = lane(b, c);
            let [c0, c1] = lane(c, vdupq_n_u64(0));
            let first = vandq_u64(vorrq_u64(a0, a1), vdupq_n_u64(0xffff_ffff_0000_0000));
            let last = vorrq_u64(
                vandq_u64(c0, vdupq_n_u64(self.last[0])),
                vandq_u64(c1, vdupq_n_u64(self.last[1])),
            );
            let hits = vorrq_u64(vorrq_u64(first, last), vorrq_u64(b0, b1));
            [
                vgetq_lane_u64::<0>(hits) != 0,
                vgetq_lane_u64::<1>(hits) != 0,
            ]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keccak256;

    #[test]
    fn block_zero_count_excludes_padding_and_fits_in_a_byte() {
        for count in 0..=20 * WIDTH {
            let pairs = std::array::from_fn(|row| {
                std::array::from_fn(|lane| {
                    let bytes: [u8; 16] = std::array::from_fn(|i| {
                        let slot = row * 2 + i / 8;
                        let byte = lane * 8 + i % 8;
                        // The four bytes before each address stay zero.
                        u8::from(byte >= 4 && slot * 20 + byte - 4 >= count)
                    });
                    // SAFETY: the input array contains 16 readable bytes.
                    unsafe { vreinterpretq_u64_u8(vld1q_u8(bytes.as_ptr())) }
                })
            });
            assert_eq!(usize::from(zeros(&pairs)), count);
        }
    }

    #[test]
    fn short_patterns_at_every_offset() {
        // Keep the four bytes before each address nonzero. Check both
        // lanes independently, including spurious matches in that padding
        // and beyond the last byte when a shift brings in zeros.
        for seed in 0..8 {
            let mut bytes = [keccak256(&[seed]), keccak256(&[seed + 10])];
            bytes[0][..4].fill(0xff);
            bytes[1][..4].fill(0xab);
            bytes[1][23] = 0xcd;
            let text = bytes.map(|b| hex::encode(&b[4..24]));
            let pair = std::array::from_fn(|i| {
                let [x, y] =
                    bytes.map(|b| u64::from_le_bytes(b[8 * i..8 * i + 8].try_into().unwrap()));
                // SAFETY: NEON is enabled.
                unsafe { vcombine_u64(vcreate_u64(x), vcreate_u64(y)) }
            });
            let check = |s: &str| {
                assert_eq!(
                    Short::new(s).matches(pair),
                    text.each_ref().map(|t| t.contains(s)),
                    "{s} in {text:?}"
                );
            };
            for s in [
                "f", "ff", "fff", "ffff", "aba", "d0", "cd0", "d00", "cd00", "d000",
            ] {
                check(s);
            }
            for address in &text {
                for n in 1..=4 {
                    for pos in 0..=40 - n {
                        check(&address[pos..pos + n]);
                    }
                }
            }
        }
    }
}
