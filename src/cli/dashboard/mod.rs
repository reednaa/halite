mod charts;
mod distribution;
mod frame;
pub(super) mod mock;
mod stats;

use super::{
    args::{CurveStyle, Theme},
    checkpoint::Plan,
    output::{device, elapsed, grouped, rank_line, rate, speed, thermal, threads},
};
use anyhow::Result;
use crossterm::{
    cursor::{Hide, Show},
    event::{self, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    style::ResetColor,
    terminal::{self, DisableLineWrap, EnableLineWrap, EnterAlternateScreen, LeaveAlternateScreen},
};
use frame::{Frame, Ink::*};
use halite::{
    Address, checksum,
    engine::{
        Action, Event, Miner, Progress, Record,
        optimise::{Command, Phase, Status},
    },
    odds,
};
use stats::Stats;
use std::{
    collections::VecDeque,
    io::{self, IsTerminal},
    time::{Duration, Instant},
};

struct Screen;
impl Screen {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let screen = Self;
        execute!(io::stderr(), EnterAlternateScreen, Hide, DisableLineWrap)?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            io::stderr(),
            ResetColor,
            EnableLineWrap,
            Show,
            LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

pub struct Dashboard {
    _screen: Screen,
    prev: Frame,
    size: (u16, u16),
    color: bool,
    theme: Theme,
    last: Option<Instant>,
    view: View,
    command: Command,
}

struct Shortcut {
    key: &'static str,
    when: Instant,
    message: Option<String>,
}

struct View {
    tuning: Option<Status>,
    panel: bool,
    shortcut: Option<Shortcut>,
    mock: bool,
    cdf: bool,
    progression: bool,
    flash: Option<(Instant, frame::Ink)>,
    curve_style: CurveStyle,
    stats: Stats,
    records: VecDeque<(Duration, Record)>,
    cpu: usize,
    gpu: String,
    chance: Option<f64>,
    zeros: Option<odds::ZeroOdds>,
    record_start: u128,
}

impl Dashboard {
    pub fn open(
        plan: &Plan,
        miner: &Miner,
        curve_style: CurveStyle,
        theme: Theme,
    ) -> Result<Option<Self>> {
        Self::enter(plan, curve_style, theme, Some(miner))
    }

    fn enter(
        plan: &Plan,
        curve_style: CurveStyle,
        theme: Theme,
        miner: Option<&Miner>,
    ) -> Result<Option<Self>> {
        if !io::stdin().is_terminal()
            || !io::stderr().is_terminal()
            || !io::stdout().is_terminal()
            || std::env::var("TERM").is_ok_and(|s| s == "dumb")
        {
            return Ok(None);
        }
        let chance = plan.goal.probability();
        let zeros = odds::ZeroOdds::for_goal(&plan.goal);
        let color = std::env::var_os("NO_COLOR").is_none();
        let screen = Screen::enter()?;
        Ok(Some(Self {
            _screen: screen,
            prev: Frame::default(),
            size: (0, 0),
            color,
            theme,
            last: None,
            command: Command::Continue,
            view: View {
                tuning: None,
                panel: false,
                mock: miner.is_none(),
                cdf: false,
                progression: false,
                flash: None,
                shortcut: None,
                curve_style: if color {
                    curve_style
                } else {
                    CurveStyle::Braille
                },
                stats: Stats::default(),
                records: VecDeque::new(),
                cpu: miner.map_or(10, Miner::threads),
                gpu: miner.map_or_else(|| "Simulated".into(), |_| "starting".into()),
                chance,
                zeros,
                record_start: 0,
            },
        }))
    }

    pub fn refresh_gpu(&mut self, miner: &Miner) {
        if self.view.gpu == "starting" && !miner.gpu_pending() {
            self.view.gpu = miner.gpu_name().unwrap_or_else(|| "off".into());
        }
    }

    fn pressed(&mut self, key: &'static str, message: Option<String>) {
        self.view.shortcut = Some(Shortcut {
            key,
            when: Instant::now(),
            message,
        });
        self.last = None;
    }

    pub fn adaptive_update(
        &mut self,
        plan: &Plan,
        ev: Event,
        p: &Progress,
        status: Status,
    ) -> Result<Action> {
        self.view.tuning = Some(status);
        self.update(plan, ev, p)
    }

    pub fn command(&mut self) -> Command {
        std::mem::take(&mut self.command)
    }

    pub fn update(&mut self, plan: &Plan, ev: Event, p: &Progress) -> Result<Action> {
        if ev == Event::Finished {
            return Ok(Action::Continue);
        }
        if ev == Event::Record
            && let Some(hit) = p.best
        {
            self.view.record(plan, p, hit);
            self.last = None;
        }
        let mut action = Action::Continue;
        while event::poll(Duration::ZERO)? {
            match event::read()? {
                event::Event::Resize(_, _) => self.last = None,
                event::Event::Key(k) if k.kind == KeyEventKind::Press => match k.code {
                    KeyCode::Char('q' | 'Q') | KeyCode::Esc => return Ok(Action::Stop),
                    KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => {
                        return Ok(Action::Stop);
                    }
                    KeyCode::Char(' ' | 'p' | 'P') => {
                        self.pressed("Space", None);
                        action = if action == Action::TogglePause {
                            Action::Continue
                        } else {
                            Action::TogglePause
                        };
                    }
                    KeyCode::Char('o') if !self.view.mock => {
                        self.view.panel = !self.view.panel;
                        self.last = None;
                    }
                    KeyCode::Char(key @ ('O' | 'l' | 'x')) if self.view.tuning.is_some() => {
                        let phase = self.view.tuning.unwrap().phase;
                        self.command = match key {
                            'O' if matches!(phase, Phase::Off | Phase::Locked) => Command::Start {
                                once: false,
                                seed: None,
                            },
                            'x' if phase != Phase::Off => Command::Reset,
                            _ if phase != Phase::Off => Command::Lock,
                            _ => Command::Continue,
                        };
                        self.last = None;
                    }
                    KeyCode::Char('c' | 'C') => {
                        self.pressed("c", None);
                        self.view.cdf = self.view.progression || !self.view.cdf;
                        self.view.progression = false;
                    }
                    KeyCode::Char('r' | 'R') if plan.goal.is_ranked() => {
                        self.pressed("r", None);
                        self.view.progression = !self.view.progression;
                    }
                    KeyCode::Char(c @ ('s' | 'a')) if !self.view.mock => {
                        let msg = if let Some(hit) = p.best {
                            let (name, value) = if c == 's' {
                                (
                                    "Salt",
                                    format!("0x{}", hex::encode(plan.job.salt(hit.counter))),
                                )
                            } else {
                                ("Address", checksum(&hit.address))
                            };
                            if copy(&value) {
                                format!("{name} copied")
                            } else {
                                "Clipboard unavailable".into()
                            }
                        } else {
                            "Waiting for a match".into()
                        };
                        self.pressed(if c == 's' { "s" } else { "a" }, Some(msg));
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        // The engine applies a pause after this callback. Redraw on the
        // next tick with the updated state instead of painting stale data.
        if action == Action::TogglePause {
            return Ok(action);
        }
        let interval = if self.view.flash.is_some() {
            if self
                .view
                .flash
                .is_some_and(|(t, _)| t.elapsed() >= Duration::from_millis(400))
            {
                self.view.flash = None;
                self.last = None;
            }
            40
        } else {
            210
        };
        if self
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(interval))
        {
            return Ok(action);
        }
        let (cols, rows) = terminal::size()?;
        let size = if cols == 0 || rows == 0 {
            (80, 24)
        } else {
            (cols, rows)
        };
        let w = (size.0 as usize)
            .saturating_sub(if size.0 >= 76 { 4 } else { 0 })
            .clamp(1, 118);
        let h = (size.1 as usize)
            .saturating_sub(if size.1 >= 26 { 2 } else { 0 })
            .clamp(1, 40);
        let origin = ((size.0 - w as u16) / 2, (size.1 - h as u16) / 2);
        self.view.stats.sample(p);
        let mut frame = Frame::new(w, h, self.theme);
        self.view.draw(&mut frame, plan, p);
        frame.paint(&self.prev, origin, self.color, size != self.size)?;
        self.size = size;
        self.prev = frame;
        self.last = Some(Instant::now());
        Ok(action)
    }
}

#[cfg(target_os = "macos")]
fn copy(value: &str) -> bool {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    let Ok(mut child) = Command::new("/usr/bin/pbcopy")
        .stdin(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let written = child
        .stdin
        .take()
        .is_some_and(|mut input| input.write_all(value.as_bytes()).is_ok());
    child.wait().is_ok_and(|s| s.success()) && written
}

#[cfg(not(target_os = "macos"))]
fn copy(_: &str) -> bool {
    false
}

fn address(
    frame: &mut Frame,
    x: usize,
    y: usize,
    plan: &Plan,
    a: &Address,
    flash: Option<(Instant, frame::Ink)>,
) {
    let text = checksum(a);
    frame.put(x, y, Muted, "0x");
    let bright = plan.goal.highlights(a);
    let tint =
        flash.map(|(t, accent)| (accent, (1. - t.elapsed().as_secs_f64() / 0.4).clamp(0., 1.)));
    for (i, &mark) in bright.iter().enumerate() {
        frame.put(
            x + 2 + i,
            y,
            tint.map_or(if mark { Primary } else { Text }, |(accent, strength)| {
                if mark {
                    Primary
                } else {
                    frame.flash(Text, accent, strength)
                }
            }),
            &text[i + 2..i + 3],
        );
    }
}

impl View {
    fn record(&mut self, plan: &Plan, p: &Progress, hit: Record) {
        let previous = self.records.front().map(|(_, r)| r);
        if previous
            .is_none_or(|prev| plan.goal.score(&hit.address) > plan.goal.score(&prev.address))
        {
            self.record_start = p.total();
        }
        let milestone =
            !plan.goal.is_leading() && hit.rank.total > previous.map_or(0, |r| r.rank.total);
        if hit.device != halite::engine::Device::Checkpoint {
            self.flash = Some((Instant::now(), if milestone { Highlight } else { Primary }));
        }
        self.records.push_front((p.elapsed, hit));
        self.records.truncate(32);
    }

    fn optimiser_panel(f: &mut Frame, s: Status, now: f64) {
        f.put(
            0,
            2,
            Primary,
            &format!(
                "OPTIMISER   {:?}   {}s",
                s.phase,
                s.remaining.as_secs_f64().ceil()
            ),
        );
        f.put(
            0,
            3,
            Muted,
            "O toggle   l lock best   x reset   o back   q finish",
        );
        f.put(0, 5, Muted, "                     Current          Best");
        for (i, (name, current, best)) in [
            ("CPU workers", s.current.workers, s.best.workers),
            (
                "CPU batch",
                s.current.cpu_batch as usize,
                s.best.cpu_batch as usize,
            ),
            (
                "CPU load %",
                s.current.cpu_load as usize,
                s.best.cpu_load as usize,
            ),
            (
                "GPU load %",
                s.current.gpu_load as usize,
                s.best.gpu_load as usize,
            ),
            (
                "GPU batch",
                s.current.gpu_batch as usize,
                s.best.gpu_batch as usize,
            ),
            ("In flight", s.current.depth, s.best.depth),
        ]
        .into_iter()
        .enumerate()
        {
            f.put(
                0,
                6 + i,
                Text,
                &format!("{name:<18}{current:>10}{best:>14}"),
            );
        }
        f.put(
            0,
            13,
            Primary,
            &format!("Live {}    Best {}", speed(now), speed(s.best_rate)),
        );
        f.put(
            0,
            14,
            Muted,
            &format!(
                "Baseline {}    {} accepted / {} trials",
                speed(s.baseline_rate),
                s.accepted,
                s.trials
            ),
        );
        if s.baseline_rate > 0. {
            f.put(
                0,
                16,
                Muted,
                &format!(
                    "Best vs baseline {:+.2}%",
                    100. * (s.best_rate / s.baseline_rate - 1.)
                ),
            );
        }
    }

    fn draw(&self, f: &mut Frame, plan: &Plan, p: &Progress) {
        let w = f.width();
        let h = f.height();
        let (cpu_rate, gpu_rate) = if p.paused {
            (0., 0.)
        } else {
            (self.stats.cpu, self.stats.gpu)
        };
        let now = cpu_rate + gpu_rate;
        let status = if self.mock {
            if p.paused { "MOCK PAUSED" } else { "MOCK" }
        } else if p.paused {
            "PAUSED"
        } else if plan.limits.benchmark {
            "BENCHMARK"
        } else {
            "MINING"
        };
        let label = if p.paused { Highlight } else { Primary };
        let time = elapsed(p.elapsed.as_secs());
        f.put(0, 0, Primary, "HALITE");
        if w >= 38 {
            f.right(0, label, &format!("{status}   {time}"));
        }
        if let Some(s) = self.tuning {
            if self.panel {
                Self::optimiser_panel(f, s, now);
                return;
            }
            if w >= 76 {
                let text = if s.phase == Phase::Off {
                    "[o] tune".into()
                } else {
                    format!("[o] {:?}", s.phase)
                };
                f.put(8, 0, Secondary, &text);
            }
        }
        let factory = plan.job.factory();
        let mut goal = plan.goal.to_string();
        if factory.method == halite::Method::Create3
            || factory.derivation != halite::SaltDerivation::Raw
        {
            goal = format!("{}  ·  {goal}", super::output::factory_label(factory));
        }
        if h < 18 || w < 76 {
            f.put(0, 1, Muted, &goal);
            f.put(
                0,
                2,
                label,
                &format!("{}   {}", speed(now), grouped(p.total())),
            );
            f.put(
                0,
                3,
                Muted,
                &format!("CPU {}   GPU {}", speed(cpu_rate), speed(gpu_rate)),
            );
            if let Some(hit) = p.best {
                address(f, 0, 5, plan, &hit.address, self.flash);
                let salt = format!("0x{}", hex::encode(plan.job.salt(hit.counter)));
                for (i, part) in salt.as_bytes().chunks(w).enumerate() {
                    f.put(0, 6 + i, Text, std::str::from_utf8(part).unwrap());
                }
            }
            if h >= 5 {
                self.footer(f, p.paused, plan.goal.is_ranked(), true);
            }
            return;
        }
        let time_frac = plan
            .limits
            .duration
            .map_or(0., |d| p.elapsed.as_secs_f64() / d.as_secs_f64());
        let count_frac = plan
            .limits
            .attempts
            .map_or(0., |n| p.total() as f64 / n as f64);
        if plan.limits.duration.is_some() || plan.limits.attempts.is_some() {
            let fraction = time_frac.max(count_frac).min(1.);
            let mut info = format!("{:.1}%", fraction * 100.);
            if fraction > 0. && w > 78 {
                let eta = p.elapsed.as_secs_f64() * (1. - fraction) / fraction;
                info.push_str(&format!("  ·  {} left", elapsed(eta as u64)));
            }
            f.put((w - info.chars().count()) / 2, 0, Muted, &info);
        }
        if let Some(n) = plan.limits.stop_zeros {
            goal.push_str(&format!("  ·  target {n}"));
        }
        let heat = thermal();
        let heat_label = format!("thermal {heat}");
        f.put(0, 1, Text, &goal);
        if w >= goal.len() + heat_label.len() + 3 {
            f.right(
                1,
                if heat == "nominal" { Muted } else { Highlight },
                &heat_label,
            );
        }
        f.rule(2);
        let cpu = w / 3;
        let gpu = w * 2 / 3;
        f.put(0, 3, Muted, "CURRENT");
        f.put(
            cpu,
            3,
            Muted,
            &format!(
                "CPU · {}",
                threads(self.tuning.map_or(self.cpu, |s| s.current.workers))
            ),
        );
        f.put(gpu, 3, Muted, &format!("GPU · {}", self.gpu));
        f.put(0, 4, Primary, &speed(now));
        f.put(cpu, 4, Text, &speed(cpu_rate));
        f.put(gpu, 4, Secondary, &speed(gpu_rate));
        self.stats.graphs(f);
        f.put(0, 6, Text, &format!("{} salts", grouped(p.total())));
        f.right(6, Muted, &format!("{} average", speed(rate(p.total(), p))));
        f.rule(7);

        f.put(
            0,
            8,
            Muted,
            if plan.goal.is_ranked() {
                "BEST RANK"
            } else {
                "MATCH"
            },
        );
        if let Some(hit) = p.best {
            f.right(
                8,
                Primary,
                &format!(
                    "{}  ·  {}",
                    device(hit.device),
                    if self.mock { "simulated" } else { "verified" }
                ),
            );
            f.put(0, 9, Muted, "ADDRESS");
            address(f, 10, 9, plan, &hit.address, self.flash);
            f.put(0, 10, Muted, "SALT");
            f.put(
                10,
                10,
                Text,
                &format!("0x{}", hex::encode(plan.job.salt(hit.counter))),
            );
            f.put(0, 11, Highlight, &rank_line(&plan.goal, &hit.address));
        } else {
            f.put(0, 9, Muted, "Searching…");
            if let Some(limit) = plan.limits.attempts {
                f.put(
                    0,
                    10,
                    Text,
                    &format!("{} salts remaining", grouped(u128::from(limit) - p.total())),
                );
            }
        }
        let history = self.distribution(f, plan, p, self.stats.cpu + self.stats.gpu);
        if h >= 20 {
            let bottom = h - 4;
            let proxy = factory.method == halite::Method::Create3;
            let label = match (proxy, w) {
                (true, 76) => "PROXY",
                (true, _) => "PROXY HASH",
                _ => "INIT HASH",
            };
            let column = (label.len() + 1).max(10);
            f.put(0, bottom, Muted, "DEPLOYER");
            f.put(
                column,
                bottom,
                Text,
                &checksum(&factory.deployment.deployer),
            );
            f.put(0, bottom + 1, Muted, label);
            f.put(
                column,
                bottom + 1,
                Text,
                &format!("0x{}", hex::encode(factory.deployment.init_code_hash)),
            );
            if bottom > history + 2 {
                f.put(0, history, Muted, "RECENT RECORDS");
                let leading = plan.goal.is_leading();
                // Leave a space after the address, which ends at column 57.
                let zeros = if w >= 84 { "ZERO BYTES" } else { "00" };
                if leading {
                    f.right(history, Muted, "RUN DIGITS");
                } else {
                    f.right(history, Muted, &format!("{zeros} PAIRS ENDS LEAD"));
                }
                for (i, (when, hit)) in self.records.iter().take(bottom - history - 2).enumerate() {
                    let y = history + 1 + i;
                    f.put(0, y, Muted, &elapsed(when.as_secs()));
                    f.put(10, y, Secondary, device(hit.device));
                    address(f, 15, y, plan, &hit.address, None);
                    if leading {
                        f.right(y, Text, &plan.goal.zero_run(&hit.address).to_string());
                    } else {
                        let rank = hit.rank;
                        f.right(
                            y,
                            Text,
                            &format!(
                                "{:>width$} {:>5} {:>4} {:>4}",
                                rank.total,
                                rank.pairs,
                                rank.ends,
                                rank.leading,
                                width = zeros.len(),
                            ),
                        );
                    }
                }
                f.rule(bottom - 1);
            }
        }
        f.rule(h - 2);
        self.footer(f, p.paused, plan.goal.is_ranked(), false);
    }

    fn footer(&self, f: &mut Frame, paused: bool, ranked: bool, compact: bool) {
        let y = f.height() - 1;
        let active = self.shortcut.as_ref().filter(|s| {
            s.when.elapsed()
                < if s.message.is_some() {
                    Duration::from_secs(2)
                } else {
                    Duration::from_millis(900)
                }
        });
        if let Some(s) = active
            && let Some(message) = &s.message
        {
            f.put(0, y, Highlight, &format!("[{}]", s.key));
            f.put(4, y, Primary, message);
            return;
        }

        // Reserve the bracket columns so a keypress never shifts its neighbors.
        let mut x = 0;
        let mut hint = |key: &str, label: &str, width: usize| {
            if active.is_some_and(|s| s.key == key) {
                f.put(x, y, Highlight, &format!("[{key}] {label}"));
            } else {
                f.put(x, y, Muted, &format!(" {key}  {label}"));
            }
            x += key.len() + width + 4;
        };
        let gesture = if paused { "resume" } else { "pause" };
        if compact {
            hint("q", "finish", 6);
            hint("Space", gesture, 6);
            return;
        }
        hint("Space", gesture, 6);
        hint(
            "c",
            if self.cdf && !self.progression {
                "hide CDF"
            } else {
                "CDF"
            },
            8,
        );
        if ranked {
            hint("r", if self.progression { "odds" } else { "records" }, 7);
        }
        if !self.mock {
            hint("s", "salt", 4);
            hint("a", "address", 7);
        }
        hint("q", "finish", 6);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::args::Target;
    use halite::{
        Deployment, FOUNDRY, Goal, Job, Rank,
        engine::{Device, Limits},
        keccak256,
    };
    #[test]
    fn terminal_layouts() {
        let mut plan = Plan {
            job: Job {
                deployment: Deployment {
                    deployer: FOUNDRY,
                    init_code_hash: keccak256(&[0]),
                },
                salt_prefix: [0; 24],
            }
            .into(),
            goal: Goal::default(),
            limits: Limits {
                duration: Some(Duration::from_secs(120)),
                ..Default::default()
            },
            target: Target::default(),
        };
        let address = plan.job.address(0);
        let hit = Record {
            counter: 0,
            address,
            rank: Rank::of(&address),
            device: Device::Gpu,
        };
        let p = Progress {
            cpu: 3_000_000_000,
            gpu: 8_000_000_000,
            elapsed: Duration::from_secs(30),
            best: Some(hit),
            ..Default::default()
        };
        let mut v = View {
            tuning: None,
            panel: false,
            mock: false,
            cdf: false,
            progression: false,
            flash: None,
            shortcut: None,
            curve_style: CurveStyle::Braille,
            stats: Stats::default(),
            records: VecDeque::from([(Duration::from_secs(1), hit)]),
            cpu: 10,
            gpu: "Apple M1 Pro".into(),
            chance: None,
            zeros: odds::ZeroOdds::for_goal(&plan.goal),
            record_start: 0,
        };
        v.stats.sample(&p);
        v.panel = true;
        let config = halite::engine::optimise::Tuning {
            workers: 8,
            cpu_batch: 65536,
            gpu_batch: 1 << 21,
            depth: 4,
            cpu_load: 90,
            gpu_load: 100,
        };
        v.tuning = Some(Status {
            phase: Phase::Testing,
            current: config,
            best: config,
            baseline_rate: 10.,
            best_rate: 11.,
            trials: 2,
            accepted: 1,
            remaining: Duration::from_secs(7),
        });
        let mut panel = Frame::new(76, 18, Default::default());
        v.draw(&mut panel, &plan, &p);
        for label in [
            "OPTIMISER   Testing   7s",
            "CPU workers",
            "GPU batch",
            "1 accepted / 2 trials",
        ] {
            assert!(panel.plain().contains(label));
        }
        v.panel = false;
        v.tuning = None;
        for (key, message, expected) in [
            ("c", None, "[c] CDF"),
            ("r", None, "[r] records"),
            ("Space", None, "[Space] pause"),
            ("s", Some("Salt copied"), "[s] Salt copied"),
            ("a", Some("Address copied"), "[a] Address copied"),
        ] {
            v.shortcut = Some(Shortcut {
                key,
                when: Instant::now(),
                message: message.map(String::from),
            });
            let mut f = Frame::new(76, 1, Default::default());
            v.footer(&mut f, false, true, false);
            assert!(f.plain().contains(expected));
            v.shortcut.as_mut().unwrap().when -= Duration::from_secs(3);
            let mut f = Frame::new(76, 1, Default::default());
            v.footer(&mut f, false, true, false);
            assert!(!f.plain().contains('['));
            assert!(f.plain().contains("q  finish"));
        }
        v.shortcut = None;
        for (w, h) in [
            (1, 1),
            (15, 4),
            (44, 16),
            (75, 17),
            (76, 22),
            (96, 25),
            (118, 40),
        ] {
            let mut f = Frame::new(w, h, Default::default());
            v.draw(&mut f, &plan, &p);
            let text = f.plain();

            assert!(text.lines().all(|row| row.chars().count() == w));
            if w >= 6 {
                assert!(text.starts_with("HALITE"));
            }
            if w >= 44 {
                assert!(text.contains(&checksum(&address)));
            }
            if w >= 76 {
                for expected in [
                    "25.0%",
                    "366.67 MH/s",
                    "100.00 MH/s",
                    "266.67 MH/s",
                    "Better rank",
                    "Beats ",
                    "SESSION ODDS",
                    "since record",
                    "99%",
                    &format!("0x{}", hex::encode(plan.job.salt(0))),
                    &checksum(&FOUNDRY),
                    &hex::encode(plan.job.factory().deployment.init_code_hash),
                ] {
                    assert!(text.contains(expected), "{expected:?} missing\n{text}");
                }
            }
        }

        v.progression = true;
        let mut f = Frame::new(76, 20, Default::default());
        v.draw(&mut f, &plan, &p);
        let text = f.plain();
        assert!(text.contains("RECORD RARITY"));
        assert!(!text.contains("SESSION ODDS"));
        assert!(text.lines().nth(13).unwrap().contains("⣀⣀"));
        v.progression = false;
        v.cdf = true;
        for style in [CurveStyle::Blended, CurveStyle::Braille] {
            v.curve_style = style;
            let mut f = Frame::new(118, 40, Default::default());
            v.draw(&mut f, &plan, &p);
            let text = f.plain();
            assert!(text.contains("CDF 0–100%"));
            assert_eq!(text.lines().nth(14).unwrap().chars().nth(83), Some('⠉'));
        }
        v.cdf = false;

        v.records.clear();
        let mut replay = Progress::default();
        for (total, accent) in [(3, Highlight), (3, Primary), (4, Highlight)] {
            let mut address = [0x55; 20];
            address[..total].fill(0);
            let record = Record {
                address,
                rank: Rank::of(&address),
                ..hit
            };
            replay.best = Some(record);
            v.record(&plan, &replay, record);
            assert_eq!(v.flash.unwrap().1, accent);
        }

        let mut address = [0x55; 20];
        address[0] = 0;
        address[5..8].fill(0);
        address[19] = 0;
        v.records.push_front((
            Duration::ZERO,
            Record {
                address,
                rank: Rank::of(&address),
                ..hit
            },
        ));
        for (width, label) in [(76, "00"), (84, "ZERO BYTES")] {
            let mut f = Frame::new(width, 40, Default::default());
            v.draw(&mut f, &plan, &replay);
            let screen = f.plain();
            let mut rows = screen
                .lines()
                .skip_while(|line| !line.contains("RECENT RECORDS"));
            assert!(
                rows.next()
                    .unwrap()
                    .ends_with(&format!("{label} PAIRS ENDS LEAD"))
            );
            let row = rows.next().unwrap();
            assert!(row.contains(&checksum(&address)), "{row}");
            assert!(row.ends_with("  5     3    2    1"), "{row}");
        }

        // A new record resets the improvement curve, but a fixed target
        // still measures all the work done since the session started.
        plan.limits.stop_zeros = Some(6);
        let target = Progress {
            cpu: (1. / v.zeros.as_ref().unwrap().at_least(6)).round() as u128,
            gpu: 0,
            ..p
        };
        v.record_start = target.total();
        let mut f = Frame::new(76, 24, Default::default());
        v.draw(&mut f, &plan, &target);
        let screen = f.plain();
        for expected in ["Target", "1.00× mean this session", "63.21% of runs"] {
            assert!(screen.contains(expected), "{screen}");
        }

        plan.limits.stop_zeros = None;
        plan.goal = Goal::ends(Some("cafe"), Some("beef")).unwrap();
        v.chance = plan.goal.probability();
        v.zeros = None;
        let mut f = Frame::new(76, 24, Default::default());
        v.draw(&mut f, &plan, &Progress { best: None, ..p });
        let screen = f.plain();
        for expected in [
            "Match   1 in 4.29B",
            "P50",
            "P90",
            "P99",
            "▲",
            "this session",
        ] {
            assert!(screen.contains(expected), "{screen}");
        }

        plan.goal = Goal::most_leading_zeros(None).unwrap();
        v.chance = None;
        v.record_start = p.total();
        let mut f = Frame::new(76, 20, Default::default());
        v.draw(&mut f, &plan, &p);
        let screen = f.plain();
        for expected in ["Longer run", "0.00× mean since record", "DIGITS", "▲"] {
            assert!(screen.contains(expected), "{screen}");
        }

        plan.job = halite::Factory::create3(halite::CREATEX)
            .with_derivation(halite::SaltDerivation::CreateX {
                caller: None,
                chain_id: None,
            })
            .job([0; 24])
            .unwrap();
        for w in [76, 77, 100] {
            let mut f = Frame::new(w, 24, Default::default());
            v.draw(&mut f, &plan, &p);
            let text = f.plain();
            assert!(text.contains("CreateX CREATE3"));
            assert!(text.contains("PROXY"));
            assert!(text.contains(&hex::encode(halite::CREATE3_PROXY_HASH)));
        }
    }
}
