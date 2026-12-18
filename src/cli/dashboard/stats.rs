use super::super::output::elapsed;
use halite::engine::Progress;
use std::{collections::VecDeque, time::Duration};

#[derive(Default)]
pub(super) struct Stats {
    pub cpu: f64,
    pub gpu: f64,
    samples: VecDeque<(Duration, u128, u128)>,
    history: VecDeque<[f64; 3]>,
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
            self.history
                .push_back([self.cpu + self.gpu, self.cpu, self.gpu]);
            if self.history.len() > 160 {
                self.history.pop_front();
            }
        }
    }

    pub fn graphs(&self, f: &mut super::Frame) {
        let w = f.width();
        for (i, ink) in [super::Primary, super::Text, super::Secondary]
            .into_iter()
            .enumerate()
        {
            let x = w * i / 3;
            let width = w * (i + 1) / 3 - x - if i == 2 { 0 } else { 2 };
            let n = self.history.len().min(2 * width);
            let mut values: Vec<_> = self
                .history
                .iter()
                .skip(self.history.len() - n)
                .map(|v| v[i])
                .collect();
            let peak = values.iter().copied().fold(0., f64::max);
            if peak == 0. {
                continue;
            }
            // Independent scales with a minimum 10% range to damp tiny fluctuations.
            let floor = values.iter().copied().fold(peak * 0.9, f64::min);
            for v in &mut values {
                *v = (*v - floor) / (peak - floor);
            }
            let padding = width - n.div_ceil(2);
            f.put(x, 5, super::Rule, &"·".repeat(padding));
            super::charts::line(f, x + padding, 5, 1, ink, &values);
        }
    }
}

pub(super) fn compact(n: f64) -> String {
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
