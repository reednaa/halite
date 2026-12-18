//! Mine and verify CREATE2 addresses. Comparisons ignore checksum case.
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
//! Disable default features to omit CLI dependencies.

mod miner;
pub use engine::Backend;
pub use miner::{Match, Miner, PrefixSearch};

mod address;
mod goal;
mod goal_mask;
pub use goal_mask::AddressMask;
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
