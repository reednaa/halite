use crate::{Address, Batch, Candidate, Goal, Job, goal::Filter, keccak::prepare};

use super::neon;

fn address([a, b, c]: [u64; 3]) -> Address {
    let mut bytes = [0; 20];
    bytes[..4].copy_from_slice(&a.to_le_bytes()[4..]);
    bytes[4..12].copy_from_slice(&b.to_le_bytes());
    bytes[12..].copy_from_slice(&c.to_le_bytes());
    bytes
}

#[cfg(test)]
fn hashes(base: &neon::Base, low: u32) -> [[u64; 3]; 2] {
    neon::unpack(neon::hash_pair(base, low))
}

pub struct Cpu {
    job: Job,
    goal: Goal,
    filters: Vec<Filter>,
    contains: Option<[u16; 2]>,
}

impl Cpu {
    pub fn new(job: Job, goal: &Goal) -> Self {
        Self {
            job,
            goal: goal.clone(),
            filters: goal.filters(),
            contains: goal.contains_words(),
        }
    }

    pub fn search(&self, batch: Batch, floor: u32) -> Option<Candidate> {
        let base = neon::Base::new(prepare(&self.job, batch.high()));
        let mut best = None;
        let mut threshold = floor;
        if self.filters.is_empty() && self.goal.is_zeros() && floor == 0 {
            best = Some(Candidate {
                counter: batch.start,
                score: 0,
            });
            threshold = 1;
        }
        for i in (0..batch.len).step_by(2) {
            let pair = neon::hash_pair(&base, batch.start as u32 + i);
            if self.filters.is_empty() && self.goal.is_zeros() {
                if neon::zeros(pair) < ((threshold >> 18) as u8).max(1) {
                    continue;
                }
            } else if let Some(words) = self.contains
                && !neon::possible(pair, words)
            {
                continue;
            }
            let pair = neon::unpack(pair);
            for (index, lanes) in pair.into_iter().enumerate() {
                let offset = i + index as u32;
                if offset >= batch.len {
                    break;
                }
                let counter = batch.start + u64::from(offset);
                if !self.filters.is_empty()
                    && !self
                        .filters
                        .iter()
                        .any(|f| (0..3).all(|i| lanes[i] & f.mask[i] == f.value[i]))
                {
                    continue;
                }
                if self.goal.is_ranked() {
                    let score = self.goal.score(&address(lanes));
                    if score >= threshold {
                        best = Some(Candidate { counter, score });
                        threshold = score + 1;
                    }
                } else if best.is_none() {
                    best = Some(Candidate { counter, score: 0 });
                }
            }
        }
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Deployment, FOUNDRY, keccak256};

    #[test]
    fn every_byte_matches_reference() {
        let mut job = Job {
            deployment: Deployment {
                deployer: FOUNDRY,
                init_code_hash: keccak256(&[0]),
            },
            salt_prefix: [0; 24],
        };
        for high in [0, 1, 0x13579bdf, 0xffffffff] {
            let base = neon::Base::new(prepare(&job, high));
            for low in (0..1024).chain([0x12345678, 0x7fffffff, 0xfffefdfc, 0xfffffffe]) {
                let pair = hashes(&base, low);
                for (i, h) in pair.into_iter().enumerate() {
                    let counter = (u64::from(high) << 32) + u64::from(low) + i as u64;
                    assert_eq!(address(h), job.address(counter), "counter={counter:x}");
                }
            }
            job.salt_prefix = job.deployment.init_code_hash[..24].try_into().unwrap();
            job.deployment.deployer = job.address(0);
            job.deployment.init_code_hash = keccak256(&job.salt_prefix);
        }
    }
}
