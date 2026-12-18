use super::{
    Frame, Plan, Progress, View, elapsed,
    frame::Ink::{self, *},
    stats,
};

// Coordinates start at the bottom left. Each Braille cell holds two columns
// of four dots. Join adjacent samples vertically to preserve steep jumps.
pub(super) fn line(f: &mut Frame, x: usize, top: usize, rows: usize, ink: Ink, values: &[f64]) {
    if rows == 0 {
        return;
    }
    let mut prev = None;
    let mut masks = vec![0u8; rows];
    for (col, pair) in values.chunks(2).enumerate() {
        masks.fill(0);
        for (side, &v) in pair.iter().enumerate() {
            let y = (v.clamp(0., 1.) * (4 * rows - 1) as f64).round() as usize;
            let last = prev.unwrap_or(y);
            let start = if last < y {
                last + 1
            } else {
                last.saturating_sub(1).max(y)
            };
            for dot in start.min(y)..=start.max(y) {
                masks[dot / 4] |= [[64, 4, 2, 1], [128, 32, 16, 8]][side][dot % 4];
            }
            prev = Some(y);
        }
        for (i, &mask) in masks.iter().enumerate() {
            if mask != 0 {
                let c = char::from_u32(0x2800 + u32::from(mask)).unwrap();
                f.put(x + col, top + rows - 1 - i, ink, c.encode_utf8(&mut [0; 4]));
            }
        }
    }
}

impl View {
    pub(super) fn progression(&self, f: &mut Frame, plan: &Plan, p: &Progress) -> usize {
        let end = if f.height() >= 20 {
            f.height() - 4
        } else {
            f.height() - 2
        };
        let rows = (end - 14).min(8);
        f.put(
            0,
            12,
            Secondary,
            "RECORD RARITY   ·   1 in N   ·   log scale",
        );
        f.right(12, Muted, "SESSION TIME");
        let points: Vec<_> = self
            .records
            .iter()
            .rev()
            .map(|(when, hit)| {
                let prob = self.rank_probability(plan, hit);
                (when.as_secs_f64(), -prob.log10())
            })
            .collect();
        let Some(&(first, low)) = points.first() else {
            f.put(0, 13, Muted, "Waiting for a record…");
            return 14 + rows;
        };
        let high = points.last().unwrap().1;
        let width = f.width() - 12;
        let mut next = 0;
        let mut samples = Vec::new();
        let duration = p.elapsed.as_secs_f64();
        // Align to a whole cell and leave the pre-record period empty.
        let start = ((first / duration.max(f64::EPSILON)) * (width - 1) as f64).floor() as usize;
        for i in 2 * start..2 * width {
            let t = duration * (i as f64 / (2 * width - 1) as f64);
            while next + 1 < points.len() && points[next + 1].0 <= t {
                next += 1;
            }
            samples.push(if high == low {
                0.5
            } else {
                (points[next].1 - low) / (high - low)
            });
        }
        line(f, 12 + start, 13, rows, Primary, &samples);
        let label = |n: f64| stats::compact(10f64.powf(n));
        if high == low {
            f.put(0, 13 + (rows - 1) / 2, Highlight, &label(high));
        } else {
            f.put(0, 13, Highlight, &label(high));
            f.put(0, 12 + rows, Muted, &label(low));
        }
        f.put(12, 13 + rows, Muted, "00:00:00");
        f.right(13 + rows, Muted, &elapsed(p.elapsed.as_secs()));
        14 + rows
    }
}
