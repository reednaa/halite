//! Compile and validate Metal before taking any counters from the allocator.
use super::{Backend, Work};
use crate::{FactoryJob, Goal, metal::Gpu};
use anyhow::{Context, Result, anyhow};
use std::sync::{Arc, OnceLock};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    thread,
    time::Duration,
};

pub(super) struct MetalStartup {
    pub(super) result: Arc<OnceLock<Result<Gpu, String>>>,
    required: bool,
}

impl MetalStartup {
    pub(super) fn start(job: FactoryJob, goal: &Goal, backend: Backend) -> Result<Self> {
        let result = Arc::new(OnceLock::new());
        if backend == Backend::Gpu {
            let gpu = Gpu::new(job, goal).context("initializing the required Metal backend")?;
            let _ = result.set(Ok(gpu));
        } else {
            // Own the inputs so a short auto search can return while the
            // driver is still compiling. No search ranges are reserved yet.
            let output = result.clone();
            let goal = goal.clone();
            let started = thread::Builder::new()
                .name("metal-init".into())
                .spawn(move || {
                    let ready = catch_unwind(AssertUnwindSafe(|| Gpu::new(job, &goal)))
                        .unwrap_or_else(|_| Err(anyhow!("Metal initialization panicked")))
                        .map_err(|err| format!("{err:#}"));
                    let _ = output.set(ready);
                });
            if let Err(err) = started {
                let _ = result.set(Err(format!("starting Metal initialization: {err}")));
            }
        }
        Ok(Self {
            result,
            required: backend != Backend::Auto,
        })
    }

    pub(super) fn ready(&self, work: Option<&Work>) -> Result<Option<&Gpu>> {
        if !self.required
            && let Some(work) = work
        {
            while self.result.get().is_none() {
                if work.done() {
                    return Ok(None);
                }
                thread::sleep(Duration::from_millis(2));
            }
        }
        match self.result.wait() {
            Ok(gpu) => Ok(Some(gpu)),
            Err(reason) if self.required => {
                Err(anyhow!("initializing the required Metal backend: {reason}"))
            }
            Err(_) => Ok(None),
        }
    }
}
