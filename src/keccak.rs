//! Precompute fixed Keccak-256 input for the accelerated backends.

use crate::Job;

mod constants;
pub use constants::*;

/// Per 2^32 candidates, prepare the first round through theta/rho/pi with
/// a zero low counter. Only bytes 49..53 (lane 6, bits 8..40) can change.
/// By linearity, later we XOR the difference into just 11 lanes before chi.
pub fn prepare(job: &Job, high: u32) -> [u64; 25] {
    let mut block = create2_block(&job.deployment);
    block[21..45].copy_from_slice(&job.salt_prefix);
    block[45..49].copy_from_slice(&high.to_be_bytes());
    let a: [u64; 25] =
        core::array::from_fn(|i| u64::from_le_bytes(block[8 * i..8 * i + 8].try_into().unwrap()));
    let c: [u64; 5] = core::array::from_fn(|x| a[x] ^ a[x + 5] ^ a[x + 10] ^ a[x + 15] ^ a[x + 20]);
    let mut b = [0; 25];
    for i in 0..25 {
        let d = c[(i + 4) % 5] ^ c[(i + 1) % 5].rotate_left(1);
        b[pi(i)] = (a[i] ^ d).rotate_left(RHO[i]);
    }
    b
}

/// Fixed part of a factory's salt hash. Fold complete rate blocks once
/// per job, even for a very long factory-specific byte string.
#[derive(Clone, Copy)]
pub(crate) struct SaltInput {
    pub lanes: [u64; 25],
    pub offset: usize,
}

pub(crate) const RATE: usize = 136;

impl SaltInput {
    pub fn new(job: &crate::FactoryJob) -> Option<Self> {
        let prefix = job.factory().derivation.hash_prefix()?;
        let mut state = Self {
            lanes: [0; 25],
            offset: 0,
        };
        state.absorb(&prefix);
        state.absorb(&job.salt_prefix());
        Some(state)
    }

    fn absorb(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.lanes[self.offset / 8] ^= u64::from(byte) << (8 * (self.offset % 8));
            self.offset += 1;
            if self.offset == RATE {
                tiny_keccak::keccakf(&mut self.lanes);
                self.offset = 0;
            }
        }
    }

    /// Leave the variable low four bytes zero. When the counter fills
    /// or crosses the rate, the next block must absorb the padding.
    pub fn prepare(mut self, high: u32) -> Self {
        self.absorb(&high.to_be_bytes());
        let end = self.offset + 4;
        if end < RATE {
            self.lanes[end / 8] ^= 1 << (8 * (end % 8));
            self.lanes[16] ^= 1 << 63;
        }
        self
    }
}

/// Constant lanes for the CREATE2 step following a derived salt.
/// The 32-byte digest will start in byte five of lane two.
pub(crate) fn create2_template(deployment: &crate::Deployment) -> [u64; 11] {
    let block = create2_block(deployment);
    core::array::from_fn(|i| u64::from_le_bytes(block[8 * i..8 * i + 8].try_into().unwrap()))
}

fn create2_block(deployment: &crate::Deployment) -> [u8; 200] {
    let mut block = [0u8; 200];
    block[0] = 0xff;
    block[1..21].copy_from_slice(&deployment.deployer);
    block[53..85].copy_from_slice(&deployment.init_code_hash);
    block[85] = 1; // Keccak domain, distinct from NIST SHA3
    block[RATE - 1] = 0x80;
    block
}
