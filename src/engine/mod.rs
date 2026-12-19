//! Concurrent, bounded work distribution and result verification.
pub mod optimise;
mod work;
use optimise::{Command, Controller, Options, Status};

#[cfg(target_os = "macos")]
use crate::metal::Gpu;
#[cfg(target_os = "macos")]
mod startup;
use crate::{Address, Batch, Candidate, FactoryJob, Goal, Rank, cpu::Cpu};
use anyhow::{Context, Result, anyhow, ensure};
#[cfg(target_os = "macos")]
use startup::MetalStartup;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::mpsc::{self, RecvTimeoutError, SyncSender},
    thread,
    time::{Duration, Instant},
};
use work::{Shutdown, Work};

// Four half-sized dispatches kept Metal busy with the same number of
// outstanding salts as two 2²²-salt dispatches on the M1 Pro.
const GPU_IN_FLIGHT: usize = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Backend {
    #[default]
    Auto,
    Cpu,
    Gpu,
    Both,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub backend: Backend,
    /// 0 selects all logical cores.
    pub threads: usize,
    pub gpu_batch: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            backend: Backend::Auto,
            threads: 0,
            gpu_batch: 1 << 21,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Limits {
    pub start: u64,
    pub attempts: Option<u64>,
    pub duration: Option<Duration>,
    pub stop_zeros: Option<u8>,
    pub benchmark: bool,
    pub incumbent: Option<u64>,
}

impl Limits {
    pub fn check(self, goal: &Goal) -> Result<()> {
        if let Some(count) = self.attempts {
            ensure!(
                count > 0 && self.start.checked_add(count - 1).is_some(),
                "the requested range must be nonempty and fit the 64-bit counter"
            );
        }
        if let Some(n) = self.stop_zeros {
            ensure!(
                goal.is_zeros() && (1..=20).contains(&n),
                "the zero-byte target must be 1..20 in most-zeros mode"
            );
            let prefix = goal.ranked_prefix().unwrap();
            let nonzero = prefix
                .as_bytes()
                .chunks(2)
                .filter(|byte| byte.iter().any(|&digit| digit != b'0'))
                .count();
            ensure!(
                usize::from(n) <= 20 - nonzero,
                "prefix {prefix} permits at most {} zero bytes",
                20 - nonzero
            );
        }
        ensure!(
            !self.benchmark || self.duration.is_some() || self.attempts.is_some(),
            "benchmark requires a duration or attempt limit"
        );
        ensure!(
            self.duration != Some(Duration::ZERO),
            "duration must be positive"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    Cpu,
    Gpu,
    Checkpoint,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Record {
    pub counter: u64,
    pub address: Address,
    pub rank: Rank,
    pub device: Device,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Tick,
    Record,
    Finished,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Continue,
    TogglePause,
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Matched,
    Exhausted,
    TimedOut,
    Stopped,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Progress {
    pub cpu: u128,
    pub gpu: u128,
    pub elapsed: Duration,
    pub paused: bool,
    pub next: u128,
    pub best: Option<Record>,
    pub reason: Option<Reason>,
}

impl Progress {
    pub fn total(self) -> u128 {
        self.cpu + self.gpu
    }

    /// A record beats another by rank, then by smaller salt. For pattern
    /// searches all matches tie. This makes finite searches deterministic
    /// even when the GPU finishes later than higher-numbered CPU work.
    fn improves(&self, c: Candidate, goal: &Goal) -> bool {
        self.best.is_none_or(|r| {
            let prev = goal.score(&r.address);
            (c.score, std::cmp::Reverse(c.counter)) > (prev, std::cmp::Reverse(r.counter))
        })
    }

    fn refresh(&mut self, work: &Work) {
        (self.elapsed, self.paused, self.next) = work.progress();
    }
}

pub struct Miner {
    job: FactoryJob,
    goal: Goal,
    cpu: Cpu,
    threads: usize,
    #[cfg(target_os = "macos")]
    gpu: Option<MetalStartup>,
    gpu_batch: u32,
    #[cfg(not(target_os = "macos"))]
    fallback: Option<String>,
}

struct Completion {
    batch: Batch,
    device: Device,
    candidate: Option<Candidate>,
}

type Results = SyncSender<Result<Completion>>;

impl Miner {
    /// Begin Metal setup in parallel with hybrid searches. GPU-only mode
    /// waits here. Benchmarks wait before starting their timed work.
    pub fn new(job: impl Into<FactoryJob>, goal: Goal, settings: Settings) -> Result<Self> {
        let job = job.into();
        ensure!(
            settings.threads <= 256,
            "too many CPU threads (maximum 256)"
        );
        ensure!(
            (1..=1 << 26).contains(&settings.gpu_batch),
            "GPU batch must be in 1..=67108864"
        );
        let threads = if settings.backend == Backend::Gpu {
            0
        } else if settings.threads > 0 {
            settings.threads
        } else {
            thread::available_parallelism().map_or(1, usize::from)
        };
        #[cfg(target_os = "macos")]
        let gpu = (settings.backend != Backend::Cpu)
            .then(|| MetalStartup::start(job.clone(), &goal, settings.backend))
            .transpose()?;
        #[cfg(not(target_os = "macos"))]
        let fallback = {
            ensure!(
                !matches!(settings.backend, Backend::Gpu | Backend::Both),
                "Metal requires macOS"
            );
            (settings.backend == Backend::Auto).then(|| "Metal requires macOS".into())
        };
        Ok(Self {
            cpu: Cpu::new(job.clone(), &goal),
            job,
            goal,
            threads,
            #[cfg(not(target_os = "macos"))]
            fallback,
            #[cfg(target_os = "macos")]
            gpu,
            gpu_batch: settings.gpu_batch,
        })
    }

    pub fn threads(&self) -> usize {
        self.threads
    }

    pub fn gpu_name(&self) -> Option<String> {
        #[cfg(target_os = "macos")]
        {
            self.gpu
                .as_ref()?
                .result
                .get()?
                .as_ref()
                .ok()
                .map(Gpu::name)
        }
        #[cfg(not(target_os = "macos"))]
        {
            None
        }
    }

    pub fn gpu_pending(&self) -> bool {
        #[cfg(target_os = "macos")]
        {
            self.gpu
                .as_ref()
                .is_some_and(|gpu| gpu.result.get().is_none())
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }

    pub fn fallback(&self) -> Option<&str> {
        #[cfg(target_os = "macos")]
        {
            self.gpu
                .as_ref()?
                .result
                .get()?
                .as_ref()
                .err()
                .map(String::as_str)
        }
        #[cfg(not(target_os = "macos"))]
        self.fallback.as_deref()
    }

    fn record(&self, counter: u64, device: Device) -> Result<Record> {
        let address = self.job.address(counter);
        ensure!(
            self.goal.matches(&address),
            "{device:?} counter {counter} failed independent address pattern verification"
        );
        Ok(Record {
            counter,
            address,
            rank: Rank::of(&address),
            device,
        })
    }

    fn finish_batch(&self, result: Completion, state: &mut Progress, work: &Work) -> Result<bool> {
        let Completion {
            batch,
            device,
            candidate,
        } = result;
        let mut changed = false;
        if let Some(c) = candidate {
            ensure!(
                c.counter >= batch.start && c.counter - batch.start < u64::from(batch.len),
                "worker returned an out-of-range salt"
            );
            if state.improves(c, &self.goal) {
                let record = self.record(c.counter, device)?;
                if self.goal.is_ranked() {
                    ensure!(
                        self.goal.score(&record.address) == c.score,
                        "{device:?} counter {} failed independent rank verification",
                        c.counter
                    );
                }
                state.best = Some(record);
                changed = true;
            }
        }
        match device {
            Device::Cpu => state.cpu += u128::from(batch.len),
            Device::Gpu => state.gpu += u128::from(batch.len),
            Device::Checkpoint => unreachable!(),
        }
        work.complete(batch, candidate.map_or(0, |c| c.score));
        Ok(changed)
    }

    pub fn run(
        &self,
        limits: Limits,
        mut observe: impl FnMut(Event, &Progress) -> Result<Action>,
    ) -> Result<Progress> {
        self.run_adaptive(limits, Options::default(), |ev, p, _| {
            Ok((observe(ev, p)?, Command::Continue))
        })
    }

    /// Send Start from the observer to enable tuning. Existing run() stays fixed.
    pub fn run_adaptive(
        &self,
        limits: Limits,
        options: Options,
        mut observe: impl FnMut(Event, &Progress, &Status) -> Result<(Action, Command)>,
    ) -> Result<Progress> {
        for percent in [options.cpu_load, options.gpu_load].into_iter().flatten() {
            ensure!((1..=100).contains(&percent), "load must be 1..100");
        }
        let mut controller = Controller::new(self.threads, self.gpu_batch, options);
        limits.check(&self.goal)?;
        let mut state = Progress {
            best: limits
                .incumbent
                .map(|n| self.record(n, Device::Checkpoint))
                .transpose()?,
            next: limits.start as u128,
            ..Default::default()
        };
        if let (Some(hit), Some(n)) = (state.best, limits.stop_zeros)
            && hit.rank.total >= n
        {
            state.reason = Some(Reason::Matched);
            observe(Event::Finished, &state, &controller.status)?;
            return Ok(state);
        }
        #[cfg(target_os = "macos")]
        if limits.benchmark
            && let Some(startup) = &self.gpu
        {
            startup.ready(None)?;
        }
        let work = Work::new(
            &limits,
            state.best.map_or(0, |r| self.goal.score(&r.address)),
            controller.status.current,
        );
        thread::scope(|scope| -> Result<()> {
            let (tx, rx) = mpsc::sync_channel((self.threads + GPU_IN_FLIGHT) * 4);
            let _cleanup = Shutdown(&work);
            #[cfg(target_os = "macos")]
            if let Some(gpu) = &self.gpu {
                spawn(scope, &tx, "metal".into(), |tx| {
                    if let Some(device) = gpu.ready(Some(&work))? {
                        gpu_worker(device, &work, tx)?;
                    }
                    Ok(())
                })?;
            }
            let allocator = &work;
            for i in 0..self.threads {
                spawn(scope, &tx, format!("cpu-{i}"), move |tx| {
                    let mut ready = None;
                    while let Some((batch, floor, load)) = allocator.cpu(i, ready) {
                        let start = (load < 100).then(Instant::now);
                        let candidate = self.cpu.search(batch, floor);
                        ready = next_dispatch(start, load);
                        if tx
                            .send(Ok(Completion {
                                batch,
                                device: Device::Cpu,
                                candidate,
                            }))
                            .is_err()
                        {
                            break;
                        }
                    }
                    Ok(())
                })?;
            }
            drop(tx);
            let mut tick = Instant::now();
            loop {
                let event = match rx.recv_timeout(tick.saturating_duration_since(Instant::now())) {
                    Ok(result) => {
                        if self.finish_batch(result?, &mut state, &work)? {
                            let hit = state.best.unwrap();
                            if !limits.benchmark
                                && (!self.goal.is_ranked()
                                    || limits.stop_zeros.is_some_and(|n| hit.rank.total >= n))
                            {
                                state.reason = Some(Reason::Matched);
                                work.command(Action::Stop);
                            }
                            Event::Record
                        } else if Instant::now() >= tick {
                            Event::Tick
                        } else {
                            continue;
                        }
                    }
                    Err(RecvTimeoutError::Timeout) => Event::Tick,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                state.refresh(&work);
                let previous = controller.status.current;
                if event == Event::Tick && state.reason.is_none() {
                    controller.tick(&state);
                }
                let (action, command) = observe(event, &state, &controller.status)?;
                if !matches!(command, Command::Continue) {
                    controller.command(
                        command,
                        state.elapsed,
                        self.gpu_name().is_some() || self.gpu_pending(),
                    );
                }
                if previous != controller.status.current {
                    work.tune(controller.status.current);
                }
                if action == Action::Stop {
                    state.reason.get_or_insert(Reason::Stopped);
                }
                work.command(action);
                if event == Event::Tick {
                    // Poll controls independently of the dashboard redraw rate.
                    tick = Instant::now() + Duration::from_millis(25);
                }
            }
            Ok(())
        })?;
        state.refresh(&work);
        ensure!(
            state.next == u128::from(limits.start) + state.total(),
            "search ended with an unfinished batch"
        );
        state
            .reason
            .get_or_insert(if limits.duration.is_some_and(|lim| state.elapsed >= lim) {
                Reason::TimedOut
            } else {
                Reason::Exhausted
            });
        observe(Event::Finished, &state, &controller.status)?;
        Ok(state)
    }
}

/// Turn a failed worker into an error on the control thread, so the
/// remaining workers are stopped even during a long unbounded search.
fn spawn<'scope, 'env>(
    scope: &'scope thread::Scope<'scope, 'env>,
    tx: &Results,
    name: String,
    run: impl FnOnce(&Results) -> Result<()> + Send + 'scope,
) -> Result<()> {
    let tx = tx.clone();
    thread::Builder::new()
        .name(name.clone())
        .spawn_scoped(scope, move || {
            let result = catch_unwind(AssertUnwindSafe(|| run(&tx)))
                .unwrap_or_else(|_| Err(anyhow!("{name} worker panicked")));
            if let Err(error) = result {
                let _ = tx.send(Err(error));
            }
        })
        .context("starting mining worker")?;
    Ok(())
}

// Pace capped workers between batches. Unrestricted workers need no clock reads.
fn next_dispatch(start: Option<Instant>, load: u8) -> Option<Instant> {
    start.map(|start| start + start.elapsed().mul_f64(100. / f64::from(load)))
}

#[cfg(target_os = "macos")]
fn gpu_worker(gpu: &Gpu, work: &Work, tx: &Results) -> Result<()> {
    let mut ready = None;
    let stream = gpu.stream();
    let mut pending = std::collections::VecDeque::with_capacity(GPU_IN_FLIGHT);
    loop {
        while let Some((batch, floor, load)) = work.gpu(pending.len(), ready) {
            pending.push_back((
                batch,
                (load < 100).then(Instant::now),
                load,
                stream.submit(batch, floor)?,
            ));
        }
        let Some((batch, start, load, cmd)) = pending.pop_front() else {
            break;
        };
        let candidate = cmd.wait()?;
        ready = next_dispatch(start, load);
        if tx
            .send(Ok(Completion {
                batch,
                device: Device::Gpu,
                candidate,
            }))
            .is_err()
        {
            break;
        }
    }
    Ok(())
}
