use crate::{
    Address, Deployment, Goal, Job, Salt,
    engine::{self, Action, Backend, Limits, Settings},
};
use anyhow::Result;

/// A prefix search starting at counter zero with a zero-filled 24-byte salt prefix.
/// Use [engine::Miner] for custom salt prefixes, time limits or progress events.
pub struct Miner {
    deployment: Deployment,
    backend: Backend,
}

/// A validated prefix ready for mining.
pub struct PrefixSearch {
    miner: Miner,
    goal: Goal,
}

/// A verified CREATE2 match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub address: Address,
    pub salt: Salt,
}

impl Miner {
    /// Select the available hardware automatically.
    pub fn new(deployment: Deployment) -> Self {
        Self {
            deployment,
            backend: Backend::Auto,
        }
    }

    /// Require a particular search backend.
    pub fn backend(mut self, backend: Backend) -> Self {
        self.backend = backend;
        self
    }

    /// Validate a hexadecimal address prefix.
    pub fn prefix(self, prefix: &str) -> Result<PrefixSearch> {
        Ok(PrefixSearch {
            miner: self,
            goal: Goal::ends(Some(prefix), None)?,
        })
    }
}

impl PrefixSearch {
    /// Require a particular search backend.
    pub fn backend(mut self, backend: Backend) -> Self {
        self.miner = self.miner.backend(backend);
        self
    }

    /// Block until a match is found or the 64-bit counter space is exhausted.
    /// Long prefixes can take an impractical amount of time.
    pub fn search(self) -> Result<Match> {
        let job = Job {
            deployment: self.miner.deployment,
            salt_prefix: [0; 24],
        };
        let settings = Settings {
            backend: self.miner.backend,
            ..Settings::default()
        };
        let result = engine::Miner::new(job, self.goal, settings)?
            .run(Limits::default(), |_, _| Ok(Action::Continue))?;
        let record = result
            .best
            .ok_or_else(|| anyhow::anyhow!("counter space exhausted"))?;
        Ok(Match {
            address: record.address,
            salt: job.salt(record.counter),
        })
    }
}
