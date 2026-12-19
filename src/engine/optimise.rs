//! Online coordinate search. Only the control thread measures or changes settings.
use super::Progress;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(serde::Serialize, serde::Deserialize))]
pub struct Tuning {
    pub workers: usize,
    pub cpu_batch: u32,
    pub cpu_load: u8,
    pub gpu_load: u8,
    pub gpu_batch: u32,
    pub depth: usize,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    pub pin_workers: bool,
    pub pin_batch: bool,
    /// Percentage duty-cycle limits. None means unrestricted.
    pub cpu_load: Option<u8>,
    pub gpu_load: Option<u8>,
}

#[derive(Clone, Copy, Debug, Default)]
pub enum Command {
    #[default]
    Continue,
    Start {
        once: bool,
        seed: Option<Tuning>,
    },
    Lock,
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "cli", derive(serde::Serialize))]
pub enum Phase {
    Off,
    Warmup,
    Baseline,
    Testing,
    Confirming,
    Settled,
    Locked,
}

#[derive(Clone, Copy, Debug)]
#[cfg_attr(feature = "cli", derive(serde::Serialize))]
pub struct Status {
    pub phase: Phase,
    pub current: Tuning,
    pub best: Tuning,
    pub baseline_rate: f64,
    pub best_rate: f64,
    pub trials: usize,
    pub accepted: usize,
    pub remaining: Duration,
}

pub(super) struct Controller {
    pub status: Status,
    initial: Tuning,
    options: Options,
    gpu: bool,
    once: bool,
    index: usize,
    start: Duration,
    count: Option<u128>,
    candidate: Tuning,
    candidate_rate: f64,
    periodic: bool,
    settled: Duration,
    slow: bool,
}

const WINDOW: Duration = Duration::from_secs(15);
const SETTLE: Duration = Duration::from_secs(2);

impl Controller {
    pub fn new(workers: usize, gpu_batch: u32, options: Options) -> Self {
        let initial = Tuning {
            workers,
            cpu_batch: 1 << 16,
            cpu_load: options.cpu_load.unwrap_or(100),
            gpu_load: options.gpu_load.unwrap_or(100),
            gpu_batch,
            depth: if options.gpu_load.unwrap_or(100) < 100 {
                1
            } else {
                super::GPU_IN_FLIGHT
            },
        };
        Self {
            status: Status {
                phase: Phase::Off,
                current: initial,
                best: initial,
                baseline_rate: 0.,
                best_rate: 0.,
                trials: 0,
                accepted: 0,
                remaining: Duration::ZERO,
            },
            initial,
            options,
            gpu: false,
            once: false,
            index: 0,
            start: Duration::ZERO,
            count: None,
            candidate: initial,
            candidate_rate: 0.,
            periodic: false,
            settled: Duration::ZERO,
            slow: false,
        }
    }

    fn valid(&self, t: Tuning) -> bool {
        let base = self.initial;
        (t.workers == base.workers
            || (!self.options.pin_workers && (1..=base.workers).contains(&t.workers)))
            && (t.cpu_batch == base.cpu_batch
                || (base.workers > 0
                    && t.cpu_batch.is_power_of_two()
                    && (1 << 14..=1 << 18).contains(&t.cpu_batch)))
            && (t.cpu_load == base.cpu_load
                || (base.workers > 0 && (25..=base.cpu_load).contains(&t.cpu_load)))
            && (t.gpu_load == base.gpu_load
                || (self.gpu && (25..=base.gpu_load).contains(&t.gpu_load)))
            && (t.gpu_load == 100 || t.depth == 1)
            && (t.gpu_batch == base.gpu_batch
                || (self.gpu
                    && !self.options.pin_batch
                    && t.gpu_batch.is_power_of_two()
                    && (1 << 18..=1 << 23).contains(&t.gpu_batch)))
            && (t.depth == base.depth || (self.gpu && base.depth > 1 && (1..=8).contains(&t.depth)))
    }

    pub fn command(&mut self, cmd: Command, now: Duration, gpu: bool) {
        match cmd {
            Command::Continue => return,
            Command::Lock => {
                self.status.current = self.status.best;
                self.status.phase = Phase::Locked;
                self.status.remaining = Duration::ZERO;
            }
            Command::Start { .. } | Command::Reset => {
                self.gpu = gpu;
                let seed = match cmd {
                    Command::Start { once, seed } => {
                        self.once = once;
                        seed.filter(|&t| self.valid(t)).unwrap_or(self.status.best)
                    }
                    _ => self.initial,
                };
                self.status = Status {
                    phase: Phase::Warmup,
                    current: seed,
                    best: seed,
                    baseline_rate: 0.,
                    best_rate: 0.,
                    trials: 0,
                    accepted: 0,
                    remaining: Duration::from_secs(10),
                };
                self.index = 0;
                self.periodic = false;
                self.slow = false;
            }
        }
        self.start = now;
        self.count = None;
    }

    fn probe(&mut self, now: Duration) {
        let best = self.status.best;
        while self.index < 12 {
            let mut t = best;
            match self.index {
                0 => t.workers = t.workers.saturating_sub(1),
                1 => t.workers += 1,
                2 => t.gpu_batch /= 2,
                3 => t.gpu_batch *= 2,
                4 => t.depth -= 1,
                5 => t.depth += 1,
                6 => t.cpu_load = t.cpu_load.saturating_sub(10),
                7 => t.cpu_load = (t.cpu_load + 10).min(self.initial.cpu_load),
                8 => {
                    // A paced dispatch must finish before timing its idle interval.
                    t.gpu_load = t.gpu_load.saturating_sub(10);
                    t.depth = 1;
                }
                9 => {
                    t.gpu_load = (t.gpu_load + 10).min(self.initial.gpu_load);
                    if best.gpu_load < 100 && t.gpu_load == 100 {
                        t.depth = self.initial.depth;
                    }
                }
                10 => t.cpu_batch /= 2,
                _ => t.cpu_batch *= 2,
            }
            self.index += 1;
            if t != best && self.valid(t) {
                self.status.current = t;
                self.status.phase = Phase::Testing;
                return;
            }
        }
        self.index = 0;
        self.settle(now);
    }

    fn settle(&mut self, now: Duration) {
        self.status.current = self.status.best;
        self.status.phase = if self.once {
            Phase::Locked
        } else {
            Phase::Settled
        };
        self.settled = now;
        self.slow = false;
    }

    pub fn tick(&mut self, p: &Progress) {
        use Phase::*;
        let now = p.elapsed;
        let phase = self.status.phase;
        if matches!(phase, Off | Locked) {
            return;
        }
        if p.paused {
            self.start = now;
            self.count = None;
            self.slow = false;
            // Discard both sides of an interrupted comparison.
            if matches!(phase, Testing | Confirming) {
                self.status.current = self.status.best;
                self.status.phase = Baseline;
                self.index = self.index.saturating_sub(1);
            }
            return;
        }
        let wait = if phase == Warmup {
            Duration::from_secs(10)
        } else if self.count.is_none() {
            SETTLE
        } else {
            WINDOW
        };
        self.status.remaining = wait.saturating_sub(now - self.start);
        if !self.status.remaining.is_zero() {
            return;
        }
        let elapsed = now - self.start;
        self.start = now;
        let Some(count) = self.count.take() else {
            if phase == Warmup {
                self.status.phase = Baseline;
            }
            self.count = Some(p.total());
            return;
        };
        let rate = (p.total() - count) as f64 / elapsed.as_secs_f64();
        match phase {
            Baseline => {
                if self.status.baseline_rate == 0. {
                    self.status.baseline_rate = rate;
                }
                self.status.best_rate = rate;
                self.probe(now);
            }
            Testing => {
                self.candidate = self.status.current;
                self.candidate_rate = rate;
                self.status.current = self.status.best;
                self.status.phase = Confirming;
            }
            Confirming => {
                // Compare B against both surrounding A windows, including drift.
                self.status.trials += 1;
                if self.candidate_rate > self.status.best_rate.max(rate) * 1.01 {
                    self.status.current = self.candidate;
                    self.status.best = self.candidate;
                    self.periodic = false;
                    self.status.best_rate = self.candidate_rate;
                    self.status.accepted += 1;
                    self.index = 0;
                    self.status.phase = Baseline;
                } else {
                    self.status.best_rate = rate;
                    if self.periodic {
                        self.settle(now);
                    } else {
                        self.probe(now);
                    }
                }
            }
            Settled => {
                let slow = rate < self.status.best_rate * 0.95;
                if (slow && self.slow) || now - self.settled >= Duration::from_secs(180) {
                    // Stable runs pay for one probe per interval. A sustained
                    // regression or an accepted change restarts a full sweep.
                    self.periodic = !(slow && self.slow);
                    if !self.periodic {
                        self.index = 0;
                    }
                    self.status.best_rate = rate;
                    self.probe(now);
                    if self.status.phase == Settled && self.periodic {
                        self.probe(now);
                    }
                }
                self.slow = slow;
            }
            _ => unreachable!(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn start(once: bool) -> Controller {
        let mut c = Controller::new(2, 1 << 21, Options::default());
        c.command(Command::Start { once, seed: None }, Duration::ZERO, false);
        c
    }

    fn window(c: &mut Controller, rate: u128) {
        let mut p = Progress {
            elapsed: c.start + Duration::from_secs(10),
            ..Default::default()
        };
        c.tick(&p);
        p.elapsed += WINDOW;
        p.cpu = rate * 10;
        p.gpu = rate * 5;
        c.tick(&p);
    }

    #[test]
    fn confirm_against_both_control_windows() {
        for (candidate, after, accepted) in [(101, 100, false), (105, 105, false), (105, 100, true)]
        {
            let mut c = start(true);
            window(&mut c, 100);
            assert_eq!(c.status.current.workers, 1);
            window(&mut c, candidate);
            assert_eq!(c.status.current.workers, 2);
            window(&mut c, after);
            assert_eq!(c.status.trials, 1);
            assert_eq!(c.status.accepted, usize::from(accepted));
            assert_eq!(c.status.best.workers, if accepted { 1 } else { 2 });
            if !accepted {
                assert_eq!(c.status.phase, Phase::Testing);
                assert_eq!(c.status.current.cpu_load, 90);
            }
        }
    }

    #[test]
    fn pause_discards_trial_and_lock_restores_best() {
        let mut c = start(false);
        window(&mut c, 100);
        window(&mut c, 200);
        c.tick(&Progress {
            elapsed: c.start,
            paused: true,
            ..Default::default()
        });
        assert_eq!(c.status.phase, Phase::Baseline);
        window(&mut c, 100);
        assert_eq!(c.status.trials, 0);
        assert_eq!(c.status.current.workers, 1);
        c.command(Command::Lock, c.start, false);
        assert_eq!(c.status.current.workers, 2);
        c.command(Command::Reset, c.start, false);
        assert_eq!(c.status.phase, Phase::Warmup);
    }

    #[test]
    fn stable_runs_rotate_one_probe_at_a_time() {
        let mut c = start(false);
        for rate in [100, 90, 100, 90, 100, 90, 100, 90, 100] {
            window(&mut c, rate);
        }
        assert_eq!(c.status.phase, Phase::Settled);
        for _ in 0..8 {
            window(&mut c, 100);
        }
        assert_eq!(c.status.current.workers, 1);
        window(&mut c, 95);
        window(&mut c, 100);
        assert_eq!(c.status.phase, Phase::Settled);
        for _ in 0..8 {
            window(&mut c, 100);
        }
        assert_eq!(c.status.current.cpu_load, 90);
    }

    #[test]
    fn two_slow_windows_restart_search() {
        let mut c = start(false);
        for rate in [100, 90, 100, 90, 100, 90, 100, 90, 100, 90] {
            window(&mut c, rate);
        }
        assert_eq!(c.status.phase, Phase::Settled);
        window(&mut c, 90);
        assert_eq!(c.status.phase, Phase::Testing);
    }

    #[test]
    fn cached_settings_and_probes_obey_pins_and_device_limits() {
        let mut c = Controller::new(
            0,
            1 << 21,
            Options {
                pin_batch: true,
                gpu_load: Some(50),
                ..Default::default()
            },
        );
        for seed in [
            Tuning {
                workers: 1,
                ..c.initial
            },
            Tuning {
                depth: 2,
                ..c.initial
            },
            Tuning {
                gpu_batch: 1 << 20,
                ..c.initial
            },
        ] {
            c.command(
                Command::Start {
                    once: true,
                    seed: Some(seed),
                },
                Duration::ZERO,
                true,
            );
            assert_eq!(c.status.current, c.initial);
        }
        window(&mut c, 100);
        assert_eq!(c.status.current.gpu_load, 40);
        window(&mut c, 95);
        window(&mut c, 100);
        assert_eq!(c.status.phase, Phase::Locked);
        let mut c = Controller::new(0, 1 << 21, Options::default());
        c.command(
            Command::Start {
                once: true,
                seed: None,
            },
            Duration::ZERO,
            true,
        );
        window(&mut c, 100);
        for (batch, depth) in [(1 << 20, 4), (1 << 22, 4), (1 << 21, 3), (1 << 21, 5)] {
            assert_eq!(
                c.status.current,
                Tuning {
                    workers: 0,
                    gpu_batch: batch,
                    depth,
                    ..c.initial
                }
            );
            window(&mut c, 95);
            window(&mut c, 100);
        }
        assert_eq!(c.status.current.gpu_load, 90);
        assert_eq!(c.status.current.depth, 1);
        window(&mut c, 95);
        window(&mut c, 100);
        assert_eq!(c.status.phase, Phase::Locked);
    }
}
