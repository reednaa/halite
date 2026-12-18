//! Apple Silicon uses paired ARM SHA-3 instructions. Other targets can
//! still run the reference path and check results against Foundry.
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
mod arm;
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
mod neon;
#[cfg(all(target_arch = "aarch64", target_feature = "sha3"))]
pub use arm::Cpu;

#[cfg(not(all(target_arch = "aarch64", target_feature = "sha3")))]
pub use portable::Cpu;
#[cfg(not(all(target_arch = "aarch64", target_feature = "sha3")))]
mod portable {
    use crate::{Batch, Candidate, Goal, Job, Rank};

    pub struct Cpu {
        job: Job,
        goal: Goal,
    }

    impl Cpu {
        pub fn new(job: Job, goal: &Goal) -> Self {
            Self {
                job,
                goal: goal.clone(),
            }
        }

        pub fn search(&self, batch: Batch, floor: u32) -> Option<Candidate> {
            let mut best = None;
            let mut threshold = floor;
            for offset in 0..batch.len {
                let counter = batch.start + u64::from(offset);
                let address = self.job.address(counter);
                if self.goal.is_zeros() {
                    let score = Rank::of(&address).score();
                    if score >= threshold {
                        best = Some(Candidate { counter, score });
                        threshold = score + 1;
                    }
                } else if self.goal.matches(&address) && best.is_none() {
                    best = Some(Candidate { counter, score: 0 });
                }
            }
            best
        }
    }
}
