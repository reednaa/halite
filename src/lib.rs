//! CREATE2 search primitives. All address comparisons ignore the checksum case.

mod address;
mod goal;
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
