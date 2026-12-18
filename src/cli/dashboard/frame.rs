//! Small retained terminal surface. All glyphs used here are single-column.
//! Skip identical rows and send the remaining changes in one write.

use anyhow::Result;
use crossterm::{
    cursor::MoveTo,
    queue,
    style::{Color, Print, SetBackgroundColor, SetForegroundColor},
    terminal::{Clear, ClearType},
};
use std::io::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ink {
    #[default]
    Text,
    Muted,
    Rule,
    Mint,
    Blue,
    Gold,
    Tint([u8; 3]),
    Blend {
        lower: [u8; 3],
        upper: [u8; 3],
    },
}

const BACKGROUND: [u8; 3] = [15, 21, 30];

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::Rgb { r, g, b }
}

impl Ink {
    pub fn flash(self, accent: Self, strength: f64) -> Self {
        let base = self.color();
        let target = accent.color();
        Self::Tint(std::array::from_fn(|i| {
            (base[i] as f64 * (1. - strength) + target[i] as f64 * strength).round() as u8
        }))
    }

    fn color(self) -> [u8; 3] {
        match self {
            Self::Tint(rgb) => rgb,
            Self::Text => [227, 237, 245],
            Self::Muted => [155, 173, 194],
            Self::Rule => [52, 67, 85],
            Self::Mint => [88, 230, 176],
            Self::Blue => [125, 186, 255],
            Self::Gold => [255, 203, 115],
            Self::Blend { lower, .. } => lower,
        }
    }
}

#[derive(Default)]
pub struct Frame {
    width: usize,
    height: usize,
    cells: Vec<(char, Ink)>,
}

impl Frame {
    pub fn new(width: usize, height: usize) -> Self {
        let width = width.min(160);
        let height = height.min(60);
        Self {
            width,
            height,
            cells: vec![(' ', Ink::Text); width * height],
        }
    }

    fn row(&self, y: usize) -> &[(char, Ink)] {
        &self.cells[y * self.width..][..self.width]
    }

    pub fn put(&mut self, x: usize, y: usize, ink: Ink, text: &str) {
        if y >= self.height || x >= self.width {
            return;
        }
        let cells = &mut self.cells[y * self.width + x..(y + 1) * self.width];
        for (cell, c) in cells.iter_mut().zip(text.chars()) {
            *cell = (if c.is_control() { ' ' } else { c }, ink);
        }
    }

    pub fn blended(&mut self, x: usize, y: usize, ink: Ink, lower: f64, upper: f64) {
        let color = ink.color();
        let shade = |coverage: f64| {
            std::array::from_fn(|i| {
                let base = BACKGROUND[i] as f64;
                (base + coverage * (color[i] as f64 - base)).round_ties_even() as u8
            })
        };
        self.put(
            x,
            y,
            Ink::Blend {
                lower: shade(lower),
                upper: shade(upper),
            },
            "▄",
        );
    }

    pub fn right(&mut self, y: usize, ink: Ink, text: &str) {
        let x = self.width.saturating_sub(text.chars().count());
        self.put(x, y, ink, text);
    }

    pub fn rule(&mut self, y: usize) {
        self.put(0, y, Ink::Rule, &"─".repeat(self.width));
    }

    pub fn width(&self) -> usize {
        self.width
    }
    pub fn height(&self) -> usize {
        self.height
    }

    pub fn paint(&self, prev: &Frame, origin: (u16, u16), color: bool, reset: bool) -> Result<()> {
        let bytes = self.encode(prev, origin, color, reset)?;
        if !bytes.is_empty() {
            let mut out = std::io::stderr().lock();
            out.write_all(&bytes)?;
            out.flush()?;
        }
        Ok(())
    }

    fn encode(
        &self,
        prev: &Frame,
        origin: (u16, u16),
        color: bool,
        reset: bool,
    ) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(3072);
        let reset = reset || (self.width, self.height) != (prev.width, prev.height);
        if reset {
            if color {
                queue!(bytes, SetBackgroundColor(rgb(BACKGROUND)))?;
            }
            queue!(bytes, Clear(ClearType::All))?;
        }
        let mut current = None;
        let mut background = BACKGROUND;
        for y in 0..self.height {
            let line = self.row(y);
            if !reset && prev.row(y) == line {
                continue;
            }
            queue!(bytes, MoveTo(origin.0, origin.1 + y as u16))?;
            for &(c, ink) in line {
                if color {
                    let bg = match ink {
                        Ink::Blend { upper, .. } => upper,
                        _ => BACKGROUND,
                    };
                    if bg != background {
                        queue!(bytes, SetBackgroundColor(rgb(bg)))?;
                        background = bg;
                    }
                }
                if color && c != ' ' && current != Some(ink) {
                    queue!(bytes, SetForegroundColor(rgb(ink.color())))?;
                    current = Some(ink);
                }
                queue!(bytes, Print(c))?;
            }
        }
        if background != BACKGROUND {
            queue!(bytes, SetBackgroundColor(rgb(BACKGROUND)))?;
        }
        Ok(bytes)
    }

    #[cfg(test)]
    pub fn plain(&self) -> String {
        (0..self.height)
            .map(|y| self.row(y).iter().map(|(c, _)| *c).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blended_background_stops_before_spaces_and_at_frame_end() {
        let mut frame = Frame::new(3, 1);
        for x in [0, 2] {
            frame.blended(x, 0, Ink::Muted, 1., 0.5);
        }
        let bytes = frame
            .encode(&Frame::default(), (0, 0), true, false)
            .unwrap();
        let mut expected = Vec::new();
        queue!(
            expected,
            SetBackgroundColor(rgb([85, 97, 112])),
            SetForegroundColor(rgb(Ink::Muted.color())),
            Print('▄'),
            SetBackgroundColor(rgb(BACKGROUND)),
            Print(' '),
            SetBackgroundColor(rgb([85, 97, 112])),
            Print('▄'),
            SetBackgroundColor(rgb(BACKGROUND))
        )
        .unwrap();
        assert!(bytes.ends_with(&expected));
    }
}
