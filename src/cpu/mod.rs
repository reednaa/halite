//! Apple Silicon overlaps paired ARM SHA-3 operations with scalar Keccak.
//! Other targets use the portable full-address implementation.
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
mod arm;
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
mod chain;
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
mod neon;
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
pub use arm::Cpu;

#[cfg(not(all(target_arch = "aarch64", target_feature = "sha3")))]
pub use portable::Cpu;
#[cfg(not(all(target_arch = "aarch64", target_feature = "sha3")))]
mod portable {
    use crate::{Batch, Candidate, FactoryJob, Goal};

    pub struct Cpu {
        job: FactoryJob,
        goal: Goal,
    }

    impl Cpu {
        pub fn new(job: impl Into<FactoryJob>, goal: &Goal) -> Self {
            Self {
                job: job.into(),
                goal: goal.clone(),
            }
        }

        pub fn search(&self, batch: Batch, floor: u32) -> Option<Candidate> {
            let mut best = None;
            let mut threshold = floor;
            for offset in 0..batch.len {
                let counter = batch.start + u64::from(offset);
                let address = self.job.address(counter);
                if self.goal.ranked_prefix() != Some("") && !self.goal.matches(&address) {
                    continue;
                }
                let score = self.goal.score(&address);
                if score >= threshold {
                    best = Some(Candidate { counter, score });
                    threshold = score + 1;
                }
            }
            best
        }
    }
}
