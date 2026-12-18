use crate::{
    Address, Factory, Goal, Salt,
    engine::{self, Action, Backend, Limits, Settings},
};
use anyhow::Result;

/// A prefix search starting at counter zero with the factory's default salt prefix.
/// Use [engine::Miner] for custom salt prefixes, time limits or progress events.
pub struct Miner {
    factory: Factory,
    backend: Backend,
}

/// A validated prefix ready for mining.
pub struct PrefixSearch {
    miner: Miner,
    goal: Goal,
}

/// A verified match with the raw factory salt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub address: Address,
    pub salt: Salt,
}

impl Miner {
    /// Select the available hardware automatically.
    pub fn new(factory: impl Into<Factory>) -> Self {
        Self {
            factory: factory.into(),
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
        let factory = self.miner.factory;
        let prefix = factory.derivation.salt_prefix();
        let job = factory.job(prefix)?;
        let settings = Settings {
            backend: self.miner.backend,
            ..Settings::default()
        };
        let result = engine::Miner::new(job.clone(), self.goal, settings)?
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
