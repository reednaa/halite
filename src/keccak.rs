//! Fixed-size, single-rate-block Keccak-256 input for EIP-1014.

use crate::Job;

mod constants;
pub use constants::*;

/// Per 2^32 candidates, prepare the first round through theta/rho/pi with
/// a zero low counter. Only bytes 49..53 (lane 6, bits 8..40) can change.
/// By linearity, later we XOR the difference into just 11 lanes before chi.
pub fn prepare(job: &Job, high: u32) -> [u64; 25] {
    let mut block = [0u8; 200];
    block[0] = 0xff;
    block[1..21].copy_from_slice(&job.deployment.deployer);
    block[21..45].copy_from_slice(&job.salt_prefix);
    block[45..49].copy_from_slice(&high.to_be_bytes());
    block[53..85].copy_from_slice(&job.deployment.init_code_hash);
    block[85] = 1; // Keccak domain, distinct from NIST SHA3
    block[135] = 0x80;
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
