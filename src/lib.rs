//! Mine and verify CREATE2 and CREATE3 addresses. Comparisons ignore checksum case.
//!
//! ```
//! use halite::{Backend, Deployment, FOUNDRY, Miner, checksum, keccak256};
//!
//! let deployment = Deployment {
//!     deployer: FOUNDRY,
//!     init_code_hash: keccak256(&[0x60, 0, 0x60, 0, 0xf3]),
//! };
//! let result = Miner::new(deployment).prefix("ca")?.backend(Backend::Cpu).search()?;
//! assert_eq!(deployment.address(&result.salt), result.address);
//! assert!(checksum(&result.address).to_lowercase().starts_with("0xca"));
//! # Ok::<(), anyhow::Error>(())
//! ```
//!
//! Use [engine] for bounded searches, ranked goals and progress reporting.
//! Use [Factory] to select CREATE3, CreateX guards or a custom salt hash.
//! The salt in a [Match] is always the raw factory input.
//!
//! ```
//! use halite::{CREATEX, Factory, SaltDerivation};
//!
//! let factory = Factory::create3(CREATEX).with_derivation(SaltDerivation::CreateX {
//!     caller: Some([0x11; 20]),
//!     chain_id: None,
//! });
//! let prefix = factory.derivation.salt_prefix();
//! let job = factory.job(prefix)?;
//! let raw_salt = job.salt(42);
//! assert_eq!(job.factory().address(&raw_salt)?, job.address(42));
//! # Ok::<(), anyhow::Error>(())
//! ```
//!
//! Disable default features to omit CLI dependencies.

mod miner;
pub use engine::Backend;
pub use miner::{Match, Miner, PrefixSearch};

mod address;
mod factory;
pub use factory::{CREATE3_PROXY_HASH, CREATEX, Factory, FactoryJob, Method, SaltDerivation};
mod goal;
mod goal_mask;
pub use goal_mask::AddressMask;
#[cfg(any(
    target_os = "macos",
    all(target_arch = "aarch64", target_feature = "sha3")
))]
mod keccak;
mod rank;

pub use address::{Address, Deployment, FOUNDRY, Job, Salt, checksum, keccak256};
pub use goal::Goal;
pub use rank::Rank;
mod batch;
pub mod cpu;
pub use batch::{Batch, Candidate};

#[cfg(target_os = "macos")]
pub mod metal;

pub mod engine;
pub mod odds;
