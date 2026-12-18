//! Small retained terminal surface. All glyphs used here are single-column.
//! Skip identical rows and send the remaining changes in one write.

use super::Theme;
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
    Primary,
    Secondary,
    Highlight,
    Tint([u8; 3]),
    Blend {
        lower: [u8; 3],
        upper: [u8; 3],
    },
}

type Rgb = [u8; 3];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Palette {
    background: Rgb,
    text: Rgb,
    muted: Rgb,
    rule: Rgb,
    primary: Rgb,
    secondary: Rgb,
    highlight: Rgb,
}

impl Theme {
    fn palette(self) -> Palette {
        match self {
            Self::Classic => Palette {
                background: [15, 21, 30],
                text: [227, 237, 245],
                muted: [155, 173, 194],
                rule: [52, 67, 85],
                primary: [88, 230, 176],
                secondary: [125, 186, 255],
                highlight: [255, 203, 115],
            },
            Self::RockSalt => Palette {
                background: [28, 19, 16],
                text: [255, 238, 219],
                muted: [196, 167, 149],
                rule: [89, 63, 50],
                primary: [255, 144, 67],
                secondary: [112, 210, 204],
                highlight: [255, 222, 129],
            },
            Self::Himalaya => Palette {
                background: [29, 18, 30],
                text: [255, 235, 244],
                muted: [192, 163, 188],
                rule: [83, 56, 81],
                primary: [255, 139, 185],
                secondary: [184, 167, 255],
                highlight: [255, 211, 154],
            },
            Self::SeaSalt => Palette {
                background: [8, 23, 38],
                text: [224, 244, 255],
                muted: [142, 177, 205],
                rule: [40, 70, 97],
                primary: [97, 175, 255],
                secondary: [92, 224, 213],
                highlight: [255, 192, 144],
            },
        }
    }
}

fn rgb([r, g, b]: [u8; 3]) -> Color {
    Color::Rgb { r, g, b }
}

impl Palette {
    fn color(self, ink: Ink) -> Rgb {
        match ink {
            Ink::Tint(rgb) => rgb,
            Ink::Text => self.text,
            Ink::Muted => self.muted,
            Ink::Rule => self.rule,
            Ink::Primary => self.primary,
            Ink::Secondary => self.secondary,
            Ink::Highlight => self.highlight,
            Ink::Blend { lower, .. } => lower,
        }
    }
}

pub struct Frame {
    palette: Palette,
    width: usize,
    height: usize,
    cells: Vec<(char, Ink)>,
}

impl Default for Frame {
    fn default() -> Self {
        Self::new(0, 0, Theme::default())
    }
}

impl Frame {
    pub fn flash(&self, base: Ink, accent: Ink, strength: f64) -> Ink {
        let base = self.palette.color(base);
        let target = self.palette.color(accent);
        Ink::Tint(std::array::from_fn(|i| {
            (base[i] as f64 * (1. - strength) + target[i] as f64 * strength).round() as u8
        }))
    }

    pub fn new(width: usize, height: usize, theme: Theme) -> Self {
        let width = width.min(160);
        let height = height.min(60);
        Self {
            palette: theme.palette(),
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
        let color = self.palette.color(ink);
        let shade = |coverage: f64| {
            std::array::from_fn(|i| {
                let base = self.palette.background[i] as f64;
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
        let reset = reset
            || self.palette != prev.palette
            || (self.width, self.height) != (prev.width, prev.height);
        if reset {
            if color {
                queue!(bytes, SetBackgroundColor(rgb(self.palette.background)))?;
            }
            queue!(bytes, Clear(ClearType::All))?;
        }
        let mut current = None;
        let mut background = self.palette.background;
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
                        _ => self.palette.background,
                    };
                    if bg != background {
                        queue!(bytes, SetBackgroundColor(rgb(bg)))?;
                        background = bg;
                    }
                }
                if color && c != ' ' && current != Some(ink) {
                    queue!(bytes, SetForegroundColor(rgb(self.palette.color(ink))))?;
                    current = Some(ink);
                }
                queue!(bytes, Print(c))?;
            }
        }
        if background != self.palette.background {
            queue!(bytes, SetBackgroundColor(rgb(self.palette.background)))?;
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
    fn theme_applies_to_flashes_and_both_halves_of_blended_cells() {
        for theme in [
            Theme::Classic,
            Theme::RockSalt,
            Theme::Himalaya,
            Theme::SeaSalt,
        ] {
            let mut frame = Frame::new(1, 1, theme);
            let palette = theme.palette();
            assert_eq!(
                frame.flash(Ink::Text, Ink::Primary, 1.),
                Ink::Tint(palette.primary)
            );
            frame.blended(0, 0, Ink::Primary, 1., 0.);
            assert_eq!(
                frame.row(0)[0].1,
                Ink::Blend {
                    lower: palette.primary,
                    upper: palette.background
                }
            );
            let plain = frame
                .encode(&Frame::default(), (0, 0), false, false)
                .unwrap();
            let mut expected = Vec::new();
            queue!(expected, Clear(ClearType::All), MoveTo(0, 0), Print('▄')).unwrap();
            assert_eq!(plain, expected);
        }
    }

    #[test]
    fn blended_background_stops_before_spaces_and_at_frame_end() {
        let mut frame = Frame::new(3, 1, Default::default());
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
            SetForegroundColor(rgb(frame.palette.muted)),
            Print('▄'),
            SetBackgroundColor(rgb(frame.palette.background)),
            Print(' '),
            SetBackgroundColor(rgb([85, 97, 112])),
            Print('▄'),
            SetBackgroundColor(rgb(frame.palette.background))
        )
        .unwrap();
        assert!(bytes.ends_with(&expected));
    }
}
