//! Independent, byte-oriented CREATE2 implementation for input and result checks.

use tiny_keccak::{Hasher, Keccak};

pub type Address = [u8; 20];
pub type Salt = [u8; 32];

/// Deterministic deployment proxy used by Foundry's `cast create2`.
pub const FOUNDRY: Address = [
    0x4e, 0x59, 0xb4, 0x48, 0x47, 0xb3, 0x79, 0x57, 0x85, 0x88, 0x92, 0x0c, 0xa7, 0x8f, 0xbf, 0x26,
    0xc0, 0xb4, 0x95, 0x6c,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Deployment {
    pub deployer: Address,
    pub init_code_hash: [u8; 32],
}

impl Deployment {
    pub fn address(&self, salt: &Salt) -> Address {
        let mut data = [0u8; 85];
        data[0] = 0xff;
        data[1..21].copy_from_slice(&self.deployer);
        data[21..53].copy_from_slice(salt);
        data[53..].copy_from_slice(&self.init_code_hash);
        keccak256(&data)[12..].try_into().unwrap()
    }
}

/// A fixed 24-byte prefix and a monotonically increasing big-endian counter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Job {
    pub deployment: Deployment,
    pub salt_prefix: [u8; 24],
}

impl Job {
    pub fn salt(&self, counter: u64) -> Salt {
        let mut salt = [0; 32];
        salt[..24].copy_from_slice(&self.salt_prefix);
        salt[24..].copy_from_slice(&counter.to_be_bytes());
        salt
    }

    pub fn address(&self, counter: u64) -> Address {
        self.deployment.address(&self.salt(counter))
    }
}

pub fn keccak256(bytes: &[u8]) -> [u8; 32] {
    let mut hash = [0u8; 32];
    let mut h = Keccak::v256();
    h.update(bytes);
    h.finalize(&mut hash);
    hash
}

/// EIP-55. Applied only to results, never to candidates in the search loop.
pub fn checksum(addr: &Address) -> String {
    let lower = hex::encode(addr);
    let hash = keccak256(lower.as_bytes());
    let mut result = String::with_capacity(42);
    result.push_str("0x");
    for (i, c) in lower.bytes().enumerate() {
        let upper = hash[i / 2] & (if i % 2 == 0 { 0x80 } else { 8 }) != 0;
        result.push(if upper { c.to_ascii_uppercase() } else { c } as char);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed<const N: usize>(s: &str) -> [u8; N] {
        hex::decode(s).unwrap().try_into().unwrap()
    }

    #[test]
    fn eip_1014() {
        let empty = "0000000000000000000000000000000000000000";
        let dead = "deadbeef00000000000000000000000000000000";
        let beef = "00000000000000000000000000000000deadbeef";
        let mut feed = [0; 32];
        feed[12..14].copy_from_slice(&[0xfe, 0xed]);
        let mut cafe = [0; 32];
        cafe[28..].copy_from_slice(&[0xca, 0xfe, 0xba, 0xbe]);
        for (deployer, salt, init, expected) in [
            (
                empty,
                [0; 32],
                "00",
                "4D1A2e2bB4F88F0250f26Ffff098B0b30B26BF38",
            ),
            (
                dead,
                [0; 32],
                "00",
                "B928f69Bb1D91Cd65274e3c79d8986362984fDA3",
            ),
            (dead, feed, "00", "D04116cDd17beBE565EB2422F2497E06cC1C9833"),
            (
                empty,
                [0; 32],
                "deadbeef",
                "70f2b2914A2a4b783FaEFb75f459A580616Fcb5e",
            ),
            (
                beef,
                cafe,
                "deadbeef",
                "60f3f640a8508fC6a86d45DF051962668E1e8AC7",
            ),
            (
                beef,
                cafe,
                &"deadbeef".repeat(11),
                "1d8bfDC5D46DC4f61D6b6115972536eBE6A8854C",
            ),
            (
                empty,
                [0; 32],
                "",
                "E33C0C7F7df4809055C3ebA6c09CFe4BaF1BD9e0",
            ),
        ] {
            let deployment = Deployment {
                deployer: fixed(deployer),
                init_code_hash: keccak256(&hex::decode(init).unwrap()),
            };
            assert_eq!(deployment.address(&salt), fixed(expected), "{init}");
        }
    }

    #[test]
    fn foundry_cast_vectors() {
        let mut job = Job {
            deployment: Deployment {
                deployer: FOUNDRY,
                init_code_hash: keccak256(&[0]),
            },
            salt_prefix: [0; 24],
        };
        assert_eq!(
            checksum(&job.address(0)),
            "0x24C4fD2Db1Cf4Cb1aEc651CC0E060A00D400e784"
        );
        job.deployment.init_code_hash = keccak256(&[0xde, 0xad, 0xbe, 0xef]);
        job.salt_prefix = fixed(&"0123456789abcdef".repeat(3));
        assert_eq!(
            checksum(&job.address(0x0123456789abcdef)),
            "0x1ac2a0D79061364683B1C28Fd94b40Bbf0F33C3F"
        );
    }
}
