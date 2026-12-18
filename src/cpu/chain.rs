//! Feed intermediate digests directly into the next eight-way permutation.
//! All byte offsets below are little-endian offsets within Keccak lanes.

use super::neon::{Block, Pair, run_kernel};
use crate::{
    Deployment,
    keccak::{RATE, RC, SaltInput, create2_template},
};
use std::arch::aarch64::*;

type Lane = uint64x2_t;

fn splat(v: u64) -> Lane {
    // SAFETY: this module requires NEON.
    unsafe { vdupq_n_u64(v) }
}

#[repr(C, align(16))]
struct Permutation {
    // Three NEON pairs and a final pair computed by the scalar stream.
    rows: [[Lane; 25]; 4],
    constants: [[u64; 2]; 24],
    scratch: [u64; 4],
}

impl Permutation {
    // Only the first four lanes of each row are overwritten. The next
    // eight salts reuse everything else, including all static padding.
    #[inline(never)]
    fn run(&mut self) {
        // SAFETY: build.rs emits straight-line SHA-3/NEON code. x28 points
        // to four 400-byte rows, followed by the constants and scratch.
        // The kernel rewrites only rows and scratch, restores x19 and
        // declares all other modified registers in run_kernel!.
        unsafe { run_kernel!(self, Permutation, "/digest.s") };
    }

    #[inline(never)]
    fn absorb(&mut self) {
        // SAFETY: same layout and register use as run(), retaining all
        // 25 lanes when another block of input follows.
        unsafe { run_kernel!(self, Permutation, "/permute.s") };
    }

    fn new(base: [Lane; 25]) -> Self {
        Self {
            rows: [base; 4],
            constants: RC.map(|v| [v; 2]),
            scratch: [0; 4],
        }
    }

    fn addresses(&self) -> [Pair; 4] {
        self.rows.each_ref().map(|a| [a[1], a[2], a[3]])
    }

    fn derive(&mut self, base: &[Lane; 25], offset: usize, low: u32) {
        let lane = offset / 8;
        let shift = 8 * (offset % 8);
        let counters: [Lane; 4] = std::array::from_fn(|row| {
            let a = low.wrapping_add(2 * row as u32);
            // SAFETY: NEON is enabled. Each half contains one low word.
            unsafe {
                vcombine_u64(
                    vcreate_u64(u64::from(a.swap_bytes())),
                    vcreate_u64(u64::from(a.wrapping_add(1).swap_bytes())),
                )
            }
        });
        // SAFETY: NEON is enabled. Signed vector shifts also handle
        // counters straddling a lane or falling on a rate boundary.
        unsafe {
            for (a, word) in self.rows.iter_mut().zip(counters) {
                if offset + 4 >= RATE {
                    *a = *base;
                } else {
                    a[..4].copy_from_slice(&base[..4]);
                }
                a[lane] = veorq_u64(base[lane], vshlq_u64(word, vdupq_n_s64(shift as i64)));
                if shift > 32 && lane < 16 {
                    a[lane + 1] = veorq_u64(
                        base[lane + 1],
                        vshlq_u64(word, vdupq_n_s64(shift as i64 - 64)),
                    );
                }
            }
            if offset + 4 >= RATE {
                self.absorb();
                let tail = offset + 4 - RATE;
                for (a, word) in self.rows.iter_mut().zip(counters) {
                    let rest = vshlq_u64(word, vdupq_n_s64(8 * tail as i64 - 32));
                    a[0] = veor3q_u64(a[0], rest, splat(1 << (8 * tail)));
                    a[16] = veorq_u64(a[16], splat(1 << 63));
                }
            }
            self.run();
        }
    }

    fn create2(&mut self, source: &Self, t: &[Lane; 11]) {
        for (a, previous) in self.rows.iter_mut().zip(&source.rows) {
            let [w, x, y, z] = [previous[0], previous[1], previous[2], previous[3]];
            a[..2].copy_from_slice(&t[..2]);
            // The effective salt occupies bytes 21..53.
            // SAFETY: NEON is enabled, and both shifts are in 1..64.
            unsafe {
                a[2] = vorrq_u64(t[2], vshlq_n_u64::<40>(w));
                a[3] = vsriq_n_u64::<24>(vshlq_n_u64::<40>(x), w);
                a[4] = vsriq_n_u64::<24>(vshlq_n_u64::<40>(y), x);
                a[5] = vsriq_n_u64::<24>(vshlq_n_u64::<40>(z), y);
                a[6] = vorrq_u64(t[6], vshrq_n_u64::<24>(z));
            }
        }
        self.run();
    }

    fn create3(&mut self, proxies: &[Pair; 4]) {
        for (a, &[x, y, z]) in self.rows.iter_mut().zip(proxies) {
            a[3] = splat(0);
            // RLP prefix, final 20 digest bytes, nonce 1, Keccak padding.
            // SAFETY: NEON is enabled, and both shifts are in 1..64.
            unsafe {
                let first = vsriq_n_u64::<16>(vshlq_n_u64::<48>(y), x);
                a[0] = vbslq_u64(splat(0xffff), splat(0x94d6), first);
                a[1] = vsriq_n_u64::<16>(vshlq_n_u64::<48>(z), y);
                a[2] = vsriq_n_u64::<16>(splat(0x0101_0000_0000_0000), z);
            }
        }
        self.run();
    }
}

pub(super) struct Chain {
    raw: Block,
    derived: Option<([Lane; 25], usize)>,
    template: [Lane; 11],
    create3: bool,
    salt: Permutation,
    initial: Permutation,
    target: Permutation,
    output: [Pair; 4],
}

impl Chain {
    pub(super) fn new(
        raw: Block,
        input: Option<SaltInput>,
        deployment: &Deployment,
        create3: bool,
    ) -> Self {
        let mut rlp = [splat(0); 25];
        rlp[16] = splat(1 << 63);
        let template = create2_template(deployment).map(splat);
        let mut create2 = rlp;
        create2[..11].copy_from_slice(&template);
        let derived = input.map(|s| (s.lanes.map(splat), s.offset));
        Self {
            raw,
            derived,
            template,
            create3,
            salt: Permutation::new(derived.map_or([splat(0); 25], |(base, _)| base)),
            initial: Permutation::new(create2),
            target: Permutation::new(rlp),
            output: [[splat(0); 3]; 4],
        }
    }

    #[inline(never)]
    pub(super) fn hash(&mut self, low: u32) -> &[Pair; 4] {
        let first = if let Some((base, offset)) = &self.derived {
            self.salt.derive(base, *offset, low);
            self.initial.create2(&self.salt, &self.template);
            self.initial.addresses()
        } else {
            *self.raw.hash(low)
        };
        self.output = if self.create3 {
            self.target.create3(&first);
            self.target.addresses()
        } else {
            first
        };
        &self.output
    }
}
