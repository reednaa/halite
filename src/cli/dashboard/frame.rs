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
}

fn rgb(hex: u32) -> Color {
    Color::Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

impl Ink {
    fn color(self) -> Color {
        rgb(match self {
            Self::Text => 0xe3edf5,
            Self::Muted => 0x9badc2,
            Self::Rule => 0x344355,
            Self::Mint => 0x58e6b0,
            Self::Blue => 0x7dbaff,
            Self::Gold => 0xffcb73,
        })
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
        let mut bytes = Vec::with_capacity(3072);
        let reset = reset || (self.width, self.height) != (prev.width, prev.height);
        if reset {
            if color {
                queue!(bytes, SetBackgroundColor(rgb(0x0f151e)))?;
            }
            queue!(bytes, Clear(ClearType::All))?;
        }
        let mut current = None;
        for y in 0..self.height {
            let line = self.row(y);
            if !reset && prev.row(y) == line {
                continue;
            }
            queue!(bytes, MoveTo(origin.0, origin.1 + y as u16))?;
            for &(c, ink) in line {
                if color && c != ' ' && current != Some(ink) {
                    queue!(bytes, SetForegroundColor(ink.color()))?;
                    current = Some(ink);
                }
                queue!(bytes, Print(c))?;
            }
        }
        if !bytes.is_empty() {
            let mut out = std::io::stderr().lock();
            out.write_all(&bytes)?;
            out.flush()?;
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn plain(&self) -> String {
        (0..self.height)
            .map(|y| self.row(y).iter().map(|(c, _)| *c).collect::<String>())
            .collect::<Vec<_>>()
            .join("\n")
    }
}
