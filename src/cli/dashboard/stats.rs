use super::super::output::elapsed;
use halite::engine::Progress;
use std::{collections::VecDeque, time::Duration};

#[derive(Default)]
pub(super) struct Stats {
    pub cpu: f64,
    pub gpu: f64,
    samples: VecDeque<(Duration, u128, u128)>,
    history: VecDeque<f64>,
    last_bar: Duration,
}

impl Stats {
    pub fn sample(&mut self, p: &Progress) {
        if p.paused {
            return;
        }
        while self.samples.len() > 1 && p.elapsed - self.samples[1].0 >= Duration::from_secs(2) {
            self.samples.pop_front();
        }
        let &(time, cpu, gpu) = self.samples.front().unwrap_or(&(Duration::ZERO, 0, 0));
        let seconds = (p.elapsed - time).as_secs_f64();
        if seconds > 0. {
            self.cpu = (p.cpu - cpu) as f64 / seconds;
            self.gpu = (p.gpu - gpu) as f64 / seconds;
        }
        self.samples.push_back((p.elapsed, p.cpu, p.gpu));
        if p.elapsed - self.last_bar >= Duration::from_millis(500) {
            self.last_bar = p.elapsed;
            self.history.push_back(self.cpu + self.gpu);
            if self.history.len() > 160 {
                self.history.pop_front();
            }
        }
    }

    pub fn graph(&self, width: usize) -> String {
        let start = self.history.len().saturating_sub(width);
        let max = self.history.iter().skip(start).copied().fold(1.0, f64::max);
        let mut text = "·".repeat(width.saturating_sub(self.history.len()));
        for &value in self.history.iter().skip(start) {
            let height = (value / max * 7.).round() as u32;
            text.push(char::from_u32(0x2581 + height).unwrap());
        }
        text
    }
}

fn compact(n: f64) -> String {
    for (scale, unit) in [(1e15, "P"), (1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "k")] {
        if n >= 1e18 {
            return format!("{n:.2e}");
        }
        if n >= scale {
            return format!("{:.2}{unit}", n / scale);
        }
    }
    format!("{n:.2}")
}

fn mean_time(t: f64) -> String {
    if t < 0.001 {
        return "<1ms".into();
    }
    if t < 1. {
        return format!("{:.1}ms", t * 1000.);
    }
    if t < 86400. {
        return elapsed(t.round() as u64);
    }
    if t < 365.25 * 86400. {
        return format!("{:.1} days", t / 86400.);
    }
    format!("{} years", compact(t / (365.25 * 86400.)))
}

pub(super) fn odds(title: &str, p: f64, rate: f64) -> String {
    if p == 0. {
        return if title == "Target" {
            "Target impossible with this prefix"
        } else {
            "Maximum possible rank"
        }
        .into();
    }
    let trials = 1. / p;
    let mut label = format!("{title}   1 in {}", compact(trials));
    if rate > 0. {
        label.push_str(&format!("   ·   {} mean", mean_time(trials / rate)));
    }
    label
}
