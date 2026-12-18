//! Two independent CREATE2 salts per NEON vector, using ARMv8.2 SHA-3.

use crate::keccak::{RC, RHO, pi};
use std::arch::{aarch64::*, asm};

pub(super) type Pair = [uint64x2_t; 3];
#[repr(align(16))]
pub(super) struct Base([[u64; 2]; 25]);

impl Base {
    pub(super) fn new(mut lanes: [u64; 25]) -> Self {
        // For the lanes influenced by the counter, undo the rotation here
        // so a single XAR can both add the counter and rotate the result.
        for (i, r) in RHO.into_iter().enumerate() {
            if i % 5 == 0 || i % 5 == 2 || i == 6 {
                let j = pi(i);
                lanes[j] = lanes[j].rotate_right(r + u32::from(i % 5 == 0));
            }
        }
        Self(lanes.map(|v| [v; 2]))
    }
}

static CONSTANTS: Base = {
    let mut out = [[0; 2]; 25];
    let mut i = 0;
    while i < 24 {
        out[i] = [RC[i]; 2];
        i += 1;
    }
    Base(out)
};

#[inline(always)]
pub(super) fn hash_pair(base: &Base, low: u32) -> Pair {
    let one = |n: u32| u64::from(n.swap_bytes()) << 8;
    let (x, y, z);
    // SAFETY: the module is compiled with SHA-3 and NEON. The generated
    // straight-line code reads only the two aligned arrays, overwrites all
    // 32 listed vectors, and returns output lanes 1..3 in v29,v30,v31.
    unsafe {
        let salt = vcombine_u64(vcreate_u64(one(low)), vcreate_u64(one(low.wrapping_add(1))));
        asm!(
            include_str!(concat!(env!("OUT_DIR"),"/pair.s")),
            base = in(reg) base.0.as_ptr(), rc = in(reg) CONSTANTS.0.as_ptr(),
            out("v0") _, out("v1") _, out("v2") _, out("v3") _,
            out("v4") _, out("v5") _, out("v6") _, out("v7") _,
            out("v8") _, out("v9") _, out("v10") _, out("v11") _,
            out("v12") _, out("v13") _, out("v14") _, out("v15") _,
            out("v16") _, out("v17") _, out("v18") _, out("v19") _,
            out("v20") _, out("v21") _, out("v22") _, out("v23") _,
            out("v24") _, out("v25") _, out("v26") _, out("v27") _,
            out("v28") _, out("v29") x, out("v30") y, inout("v31") salt => z,
            options(pure, readonly, nostack, preserves_flags),
        );
    }
    [x, y, z]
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

/// If both addresses combined have fewer zero bytes than we need, neither
/// can improve the leader. A single horizontal sum handles all 40 bytes.
#[inline(always)]
pub(super) fn zeros([a, b, c]: Pair) -> u8 {
    // SAFETY: NEON is enabled and each byte lane sums at most three flags.
    unsafe {
        let eq = |v| vceqzq_u8(vreinterpretq_u8_u64(v));
        let skip = vorrq_u64(a, vdupq_n_u64(0xffff_ffff));
        // True compares are 0xff. The sum is the negated count modulo 256.
        vaddvq_u8(vaddq_u8(eq(skip), vaddq_u8(eq(b), eq(c)))).wrapping_neg()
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
