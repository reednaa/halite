use super::{CurveStyle, Frame, Plan, Progress, View, frame::Ink::*, stats};

// Exact geometric survival, including common patterns and very rare tails.
fn log_survival(p: f64, n: u128) -> f64 {
    if n == 0 { 0. } else { n as f64 * (-p).ln_1p() }
}

fn percent(x: f64) -> String {
    if x == 0. {
        "0%".into()
    } else if x > 0.9999 {
        ">99.99%".into()
    } else if x < 0.0001 {
        "<0.01%".into()
    } else {
        format!("{:.2}%", 100. * x)
    }
}

fn time(seconds: f64) -> String {
    if !seconds.is_finite() {
        return "—".into();
    }
    if seconds < 0.001 {
        return "<1ms".into();
    }
    for (scale, unit) in [
        (31557600., "y"),
        (86400., "d"),
        (3600., "h"),
        (60., "m"),
        (1., "s"),
        (0.001, "ms"),
    ] {
        let t = seconds / scale;
        if t >= 1. {
            return if t >= 10000. {
                format!("{t:.0e}y")
            } else {
                format!("{t:.1}{unit}")
            };
        }
    }
    unreachable!()
}

fn quantile(p: f64, q: f64) -> f64 {
    ((-q).ln_1p() / (-p).ln_1p()).ceil().max(1.)
}

impl View {
    pub(super) fn rank_probability(&self, plan: &Plan, hit: &super::Record) -> f64 {
        self.zeros.as_ref().map_or_else(
            || {
                let prefix = plan.goal.ranked_prefix().unwrap_or_default().len();
                16f64.powi(-((prefix + plan.goal.zero_run(&hit.address) as usize) as i32))
            },
            |r| r.tail(hit.rank.score()),
        )
    }

    // Return the first free row for recent records.
    pub(super) fn distribution(
        &self,
        f: &mut Frame,
        plan: &Plan,
        p: &Progress,
        rate: f64,
    ) -> usize {
        let prefix = plan.goal.ranked_prefix().unwrap_or_default().len();
        let milestone = |k: u8| {
            self.zeros.as_ref().map_or_else(
                || 16f64.powi(-((prefix + k as usize) as i32)),
                |r| r.at_least(k),
            )
        };
        let best = p.best.map(|hit| {
            if plan.goal.is_leading() {
                plan.goal.zero_run(&hit.address) as u8
            } else {
                hit.rank.total
            }
        });
        let total = p.total();
        if let Some(hit) = p.best
            && plan.goal.is_ranked()
            && total > 0
        {
            let equal_or_better = self.rank_probability(plan, &hit);
            let weaker = log_survival(equal_or_better, total).exp();
            f.put(
                13,
                8,
                Highlight,
                &format!("Beats {} of runs at this work", percent(weaker)),
            );
        }
        if self.progression && plan.goal.is_ranked() {
            return self.progression(f, plan, p);
        }
        let (title, chance, n) = if let Some(prob) = self.chance {
            ("Match", prob, total)
        } else if let Some(target) = plan.limits.stop_zeros {
            ("Target", milestone(target), total)
        } else if let Some(hit) = p.best {
            let work = total.saturating_sub(self.record_start);
            if let Some(r) = &self.zeros {
                ("Better rank", r.better(hit.rank), work)
            } else {
                let k = best.unwrap() + 1;
                (
                    "Longer run",
                    if prefix + k as usize > 40 {
                        0.
                    } else {
                        milestone(k)
                    },
                    work,
                )
            }
        } else if prefix > 0 {
            ("Prefix", milestone(0), total)
        } else {
            ("First zero", milestone(1), total)
        };
        f.put(0, 12, Secondary, &stats::odds(title, chance, rate));
        if chance == 0. {
            f.rule(13);
            return 14;
        }
        let work = n as f64 * chance;
        let reached = -log_survival(chance, n).exp_m1();
        let scope = if p.best.is_some() && plan.goal.is_ranked() && plan.limits.stop_zeros.is_none()
        {
            "since record"
        } else {
            "this session"
        };
        f.put(
            0,
            13,
            Text,
            &format!(
                "{work:.2}× mean {scope}   ·   {} of runs would hit by now",
                percent(reached)
            ),
        );
        let end = if f.height() >= 20 {
            f.height() - 4
        } else {
            f.height() - 2
        };
        let rows = (end - 14).min(9);
        let mut width = f.width();
        if plan.goal.is_ranked() {
            width -= 34;
            let x = width + 2;
            let (unit, max) = if plan.goal.is_leading() {
                ("DIGITS", (40 - prefix) as u8)
            } else {
                ("BYTES", 20)
            };
            f.put(x, 14, Muted, &format!("{unit:<7} MEAN       SESSION ODDS"));
            let count = (rows - 1) as u8;
            let first = (best.unwrap_or(0) + 1)
                .saturating_sub((count - 1).min(2))
                .min((max + 1).saturating_sub(count))
                .max(1);
            for (i, k) in (first..=max).take(count as usize).enumerate() {
                let prob = milestone(k);
                if prob == 0. {
                    break;
                }
                let odds = -log_survival(prob, total).exp_m1();
                let y = 15 + i;
                let (icon, color) = match best {
                    Some(b) if b == k => ("◆", Highlight),
                    Some(b) if b > k => ("✓", Primary),
                    _ => (" ", Text),
                };
                f.put(
                    x,
                    y,
                    color,
                    &format!("{icon} {k:2}   {:>7}", time(1. / (prob * rate))),
                );
                let filled = (8. * odds).round() as usize;
                f.put(x + 16, y, Rule, "░░░░░░░░");
                f.put(x + 16, y, Secondary, &"█".repeat(filled));
                f.right(y, color, &percent(odds));
            }
        }
        let curve_rows = rows - usize::from(!plan.goal.is_ranked() && rows >= 4);
        curve(f, width, curve_rows, work, self.curve_style);
        if self.cdf {
            f.right(12, Highlight, "CDF 0–100%");
            let values: Vec<_> = (0..2 * width)
                .map(|i| {
                    let t = 5. * i as f64 / (2 * width - 1) as f64;
                    let trials = (t / chance).floor();
                    if trials == 0. {
                        0.
                    } else {
                        -(trials * (-chance).ln_1p()).exp_m1()
                    }
                })
                .collect();
            super::charts::line(f, 0, 14, (curve_rows - 2).max(1), Highlight, &values);
        }
        if !plan.goal.is_ranked() && rows >= 4 {
            let mut line = String::new();
            for q in [50, 90, 99] {
                let t = time(quantile(chance, q as f64 / 100.) / rate);
                line.push_str(&format!("P{q}  {t}      "));
            }
            f.put(0, 13 + rows, Highlight, &line);
        }
        14 + rows
    }
}

// Density in units of mean work. Pin long waits to the right edge.
fn curve(f: &mut Frame, width: usize, rows: usize, work: f64, style: CurveStyle) {
    let height = rows.saturating_sub(2).max(1);
    let scale = (width - 1) as f64 / 5.;
    let marker = (work.min(5.) * scale).round() as usize;
    let axis = 14 + height;
    for x in 0..width {
        let ink = if x < marker { Primary } else { Muted };
        match style {
            CurveStyle::Braille => {
                // Sample both dot columns of each 2×4 Braille cell, filling from the bottom.
                let [left, right] = [-0.25, 0.25].map(|offset| {
                    let t = (x as f64 + offset) / scale;
                    ((-t).exp() * (height * 4) as f64).round_ties_even() as usize
                });
                for i in 0..left.div_ceil(4).min(height) {
                    let dots = |level: usize| level.saturating_sub(4 * i).min(4);
                    let left_mask = [0, 0x40, 0x44, 0x46, 0x47][dots(left)];
                    let right_mask = [0, 0x80, 0xa0, 0xb0, 0xb8][dots(right)];
                    let block = char::from_u32(0x2800 | left_mask | right_mask).unwrap();
                    f.put(x, axis - 1 - i, ink, block.encode_utf8(&mut [0; 4]));
                }
            }
            CurveStyle::Blended => {
                // Average the density over the cell width for each half-block.
                let samples: [f64; 32] = std::array::from_fn(|i| {
                    let offset = (i as f64 + 0.5) / 32. - 0.5;
                    2. * height as f64 * (-(x as f64 + offset) / scale).exp()
                });
                for i in 0..height {
                    if samples[0] <= (2 * i) as f64 {
                        break;
                    }
                    let coverage = |half: usize| {
                        samples
                            .iter()
                            .map(|h| (h - half as f64).clamp(0., 1.))
                            .sum::<f64>()
                            / 32.
                    };
                    f.blended(x, axis - 1 - i, ink, coverage(2 * i), coverage(2 * i + 1));
                }
            }
        }
        f.put(x, axis, Rule, "─");
    }
    for (t, label) in [(1., "mean"), (10f64.ln(), "90%"), (100f64.ln(), "99%")] {
        let x = (t * scale).round() as usize;
        f.put(x, axis, Highlight, "┬");
        if rows > 2 {
            f.put(x - 1, axis + 1, Highlight, label);
        }
    }
    f.put(marker, axis, Text, if work > 5. { "▶" } else { "▲" });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_samples_both_braille_columns() {
        let mut frame = Frame::new(84, 23, Default::default());
        curve(&mut frame, 84, 9, 0.39, CurveStyle::Braille);
        let plain = frame.plain();
        assert_eq!(plain.lines().nth(14).unwrap().trim_end(), "⣿⣦⡀");
        assert!(plain.lines().nth(20).unwrap().trim_end().ends_with("⣀⡀"));
        assert_eq!(plain.lines().nth(21).unwrap().chars().nth(6), Some('▲'));
    }

    #[test]
    fn blended_curve_preserves_axis_and_tail() {
        let mut frame = Frame::new(84, 23, Default::default());
        curve(&mut frame, 84, 9, 0.39, CurveStyle::Blended);
        let plain = frame.plain();
        assert_eq!(plain.lines().nth(20).unwrap(), "▄".repeat(84));
        assert_eq!(plain.lines().nth(21).unwrap().chars().nth(6), Some('▲'));
        assert!(plain.lines().nth(22).unwrap().contains("99%"));
    }

    #[test]
    fn geometric_waits() {
        assert_eq!(log_survival(1., 0), 0.);
        assert_eq!(log_survival(1., 1).exp(), 0.);
        assert_eq!(quantile(1., 0.99), 1.);
        assert_eq!(quantile(0.5, 0.9), 4.);
        let chance = 2f64.powi(-32);
        let reached = -log_survival(chance, 1 << 32).exp_m1();
        assert_eq!(percent(reached), "63.21%");
        assert_eq!(-log_survival(1e-45, 1).exp_m1(), 1e-45);
    }
}
