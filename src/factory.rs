//! Factory inputs and independent, byte-oriented address calculation.

use crate::{Address, Deployment, Job, Salt, keccak256};
use anyhow::{Result, ensure};
use std::borrow::Cow;
use tiny_keccak::{Hasher, Keccak};

/// The canonical CreateX deployment. Override the deployer for a local copy.
pub const CREATEX: Address = [
    0xba, 0x5e, 0xd0, 0x99, 0x63, 0x3d, 0x3b, 0x31, 0x3e, 0x4d, 0x5f, 0x7b, 0xdc, 0x13, 0x05, 0xd3,
    0xc2, 0x8b, 0xa5, 0xed,
];

/// Hash of the Solmate, Solady and CreateX CREATE3 proxy creation code.
pub const CREATE3_PROXY_HASH: [u8; 32] = [
    0x21, 0xc3, 0x5d, 0xbe, 0x1b, 0x34, 0x4a, 0x24, 0x88, 0xcf, 0x33, 0x21, 0xd6, 0xce, 0x54, 0x2f,
    0x8e, 0x9f, 0x30, 0x55, 0x44, 0xff, 0x09, 0xe4, 0x99, 0x3a, 0x62, 0x31, 0x9a, 0x49, 0x7c, 0x1f,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    Create2,
    /// CREATE2 deploys the proxy, whose first CREATE deploys the target.
    Create3,
}

/// How the factory transforms its 32-byte input before executing CREATE2.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SaltDerivation {
    #[default]
    Raw,
    /// Keccak-256 of these exact bytes followed by the raw salt.
    Keccak(Vec<u8>),
    /// Explicit-salt CreateX deployments. Set the protections the caller
    /// intends to use. The chain ID is a big-endian uint256. With
    /// neither protection, a nonzero sender field is assumed to differ
    /// from msg.sender, selecting the unprotected branch.
    CreateX {
        caller: Option<Address>,
        chain_id: Option<[u8; 32]>,
    },
}

impl SaltDerivation {
    /// Deterministic starting prefix. CreateX reserves the first 21 bytes.
    pub fn salt_prefix(&self) -> [u8; 24] {
        let mut bytes = [0; 24];
        if let Self::CreateX { caller, chain_id } = self {
            if let Some(address) = caller {
                bytes[..20].copy_from_slice(address);
            }
            bytes[20] = u8::from(chain_id.is_some());
        }
        bytes
    }

    // CreateX._guard hashes ABI words, including a left-padded caller.
    // Check the encoded protections once before searching a fixed prefix.
    fn check(&self, salt: &[u8; 24]) -> Result<()> {
        if let Self::CreateX { caller, chain_id } = self {
            if let Some(sender) = caller {
                ensure!(*sender != [0; 20], "CreateX caller must be nonzero");
                ensure!(
                    salt[..20] == *sender,
                    "CreateX salt must start with the specified caller"
                );
            } else if salt[..20] != [0; 20] {
                // A nonzero prefix unrelated to msg.sender always takes
                // the unprotected branch, regardless of the flag.
                ensure!(
                    chain_id.is_none(),
                    "chain-only CreateX salts must start with 20 zero bytes"
                );
                return Ok(());
            }
            ensure!(salt[20] <= 1, "invalid CreateX protection flag in byte 21");
            ensure!(
                (salt[20] == 1) == chain_id.is_some(),
                "CreateX salt byte 21 must be 01 with a chain ID and 00 without one"
            );
        }
        Ok(())
    }

    pub(crate) fn hash_prefix(&self) -> Option<Cow<'_, [u8]>> {
        match self {
            Self::Raw => None,
            Self::Keccak(bytes) => Some(Cow::Borrowed(bytes)),
            Self::CreateX { caller, chain_id } => {
                let mut prefix = Vec::with_capacity(64);
                if let Some(sender) = caller {
                    prefix.extend_from_slice(&[0; 12]);
                    prefix.extend_from_slice(sender);
                }
                if let Some(id) = chain_id {
                    prefix.extend_from_slice(id);
                }
                Some(Cow::Owned(prefix))
            }
        }
    }

    fn hasher(&self) -> Option<Keccak> {
        self.hash_prefix().map(|prefix| {
            let mut hash = Keccak::v256();
            hash.update(&prefix);
            hash
        })
    }
}

fn derive(hasher: Option<Keccak>, salt: &Salt) -> Salt {
    let Some(mut hash) = hasher else { return *salt };
    let mut effective = [0; 32];
    hash.update(salt);
    hash.finalize(&mut effective);
    effective
}

/// A CREATE2 or CREATE3 factory and its salt handling. For CREATE3 the
/// deployment's init-code hash belongs to the proxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Factory {
    pub deployment: Deployment,
    pub method: Method,
    pub derivation: SaltDerivation,
}

impl From<Deployment> for Factory {
    fn from(deployment: Deployment) -> Self {
        Self {
            deployment,
            method: Method::Create2,
            derivation: SaltDerivation::Raw,
        }
    }
}

impl Factory {
    /// Use the target's complete creation code hash, including constructor arguments.
    pub fn create2(deployer: Address, init_code_hash: [u8; 32]) -> Self {
        Deployment {
            deployer,
            init_code_hash,
        }
        .into()
    }

    /// Use the standard proxy. Override `deployment.init_code_hash` for
    /// a custom proxy whose first CREATE also uses nonce one.
    pub fn create3(deployer: Address) -> Self {
        Self {
            deployment: Deployment {
                deployer,
                init_code_hash: CREATE3_PROXY_HASH,
            },
            method: Method::Create3,
            derivation: SaltDerivation::Raw,
        }
    }

    /// Replace the raw salt rule with the supplied factory rule.
    #[must_use]
    pub fn with_derivation(mut self, derivation: SaltDerivation) -> Self {
        self.derivation = derivation;
        self
    }

    fn check(&self, prefix: &[u8; 24]) -> Result<()> {
        if self.method == Method::Create3
            && matches!(self.derivation, SaltDerivation::CreateX { .. })
        {
            ensure!(
                self.deployment.init_code_hash == CREATE3_PROXY_HASH,
                "CreateX requires the standard CREATE3 proxy"
            );
        }
        self.derivation.check(prefix)
    }

    /// Salt used by the CREATE2 opcode, given the raw factory argument.
    pub fn effective_salt(&self, salt: &Salt) -> Result<Salt> {
        self.check(salt[..24].try_into().unwrap())?;
        Ok(derive(self.derivation.hasher(), salt))
    }

    /// Calculate the final address for a raw factory salt.
    pub fn address(&self, salt: &Salt) -> Result<Address> {
        Ok(self.address_from_effective_salt(&self.effective_salt(salt)?))
    }

    /// Predict from an already transformed CREATE2 opcode salt. For the
    /// raw argument of a deployment function use [Self::address] instead.
    pub fn address_from_effective_salt(&self, effective: &Salt) -> Address {
        let first = self.deployment.address(effective);
        match self.method {
            Method::Create2 => first,
            Method::Create3 => {
                // RLP([proxy, 1]) = d6 94 <20 bytes> 01
                let mut rlp = [0u8; 23];
                rlp[..2].copy_from_slice(&[0xd6, 0x94]);
                rlp[2..22].copy_from_slice(&first);
                rlp[22] = 1;
                keccak256(&rlp)[12..].try_into().unwrap()
            }
        }
    }

    /// Validate the salt layout and prepare reusable search inputs.
    pub fn job(self, salt_prefix: [u8; 24]) -> Result<FactoryJob> {
        self.check(&salt_prefix)?;
        let hasher = self.derivation.hasher();
        Ok(FactoryJob {
            factory: self,
            salt_prefix,
            hasher,
        })
    }
}

/// Fixed factory and raw salt prefix for one 64-bit counter space.
/// The reference hasher absorbs even very long constant prefixes once.
#[derive(Clone)]
pub struct FactoryJob {
    factory: Factory,
    salt_prefix: [u8; 24],
    hasher: Option<Keccak>,
}

impl From<Job> for FactoryJob {
    fn from(job: Job) -> Self {
        Self {
            factory: job.deployment.into(),
            salt_prefix: job.salt_prefix,
            hasher: None,
        }
    }
}

impl FactoryJob {
    pub fn factory(&self) -> &Factory {
        &self.factory
    }

    pub fn salt_prefix(&self) -> [u8; 24] {
        self.salt_prefix
    }

    pub(crate) fn raw(&self) -> Job {
        Job {
            deployment: self.factory.deployment,
            salt_prefix: self.salt_prefix,
        }
    }

    /// Raw bytes to pass to the factory.
    pub fn salt(&self, counter: u64) -> Salt {
        self.raw().salt(counter)
    }

    /// The CREATE2 opcode salt for a counter in this job.
    pub fn effective_salt(&self, counter: u64) -> Salt {
        derive(self.hasher.clone(), &self.salt(counter))
    }

    pub fn address(&self, counter: u64) -> Address {
        self.factory
            .address_from_effective_salt(&self.effective_salt(counter))
    }
}
