//! Overlap three NEON pairs with two independent scalar Keccak
//! states. All register allocation, pi permutations and scheduling happen
//! here, leaving a straight-line kernel in the search loop.
#[path = "src/keccak/constants.rs"]
mod constants;

use constants::{RHO, counter_rotations, pi};
use std::{env, fmt::Write, fs, path::PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Output {
    Address, // shared first round, output 20 bytes
    Digest,  // independent inputs, output 32 bytes
    State,   // full permutation for a rate boundary
}

impl Output {
    fn rounds(self) -> std::ops::Range<usize> {
        // Address has a separate final chi that omits lane zero.
        0..constants::RC.len() - usize::from(self == Self::Address)
    }

    fn lanes(self, round: usize) -> usize {
        if self == Self::Digest && round == constants::RC.len() - 1 {
            4
        } else {
            25
        }
    }
}

struct Kernel<const N: usize> {
    asm: String,
    state: [usize; 25],
    tmp: [usize; N],
}

impl<const N: usize> Kernel<N> {
    // Within each chi row the first two values are needed until the end.
    // Write their results to temporaries, then reuse their old registers
    // as the next two temporaries. Cells 2..4 can be updated in place.
    fn chi(&mut self) -> [[usize; 4]; 25] {
        let prev = self.state;
        std::array::from_fn(|i| {
            let x = i % 5;
            if x < 2 {
                std::mem::swap(&mut self.state[i], &mut self.tmp[x]);
            }
            let row = i - x;
            [
                self.state[i],
                prev[i],
                prev[row + (x + 1) % 5],
                prev[row + (x + 2) % 5],
            ]
        })
    }
}

// A pair uses 25 vectors for the state, six for theta and v31 for iota.
impl Kernel<7> {
    fn pair(index: usize, output: Output) -> String {
        let chained = output != Output::Address;
        let mut k = Self {
            asm: String::new(),
            state: std::array::from_fn(|i| i),
            tmp: std::array::from_fn(|i| 25 + i),
        };
        // The CREATE2 kernel shares a precomputed first round. Chained
        // hashes read eight independent states. Digest writes just
        // the first four lanes, State retains all 25 for a rate boundary.
        let base = if chained { 400 * index } else { 0 };
        if !chained {
            writeln!(k.asm, "ldr q31, [x28, #({{input}} + {})]", 16 * index).unwrap();
        }
        for i in (0..24).step_by(2) {
            let offset = base + 16 * i;
            if offset <= 1008 {
                writeln!(k.asm, "ldp q{i}, q{}, [x28, #{offset}]", i + 1).unwrap();
            } else {
                // LDP's signed immediate only covers 63 vectors.
                writeln!(k.asm, "ldr q{i}, [x28, #{offset}]").unwrap();
                writeln!(k.asm, "ldr q{}, [x28, #{}]", i + 1, offset + 16).unwrap();
            }
        }
        writeln!(k.asm, "ldr q24, [x28, #{}]", base + 384).unwrap();
        if chained {
            k.rho_pi(false);
        } else {
            for (j, r) in counter_rotations() {
                writeln!(k.asm, "xar v{j}.2d, v{j}.2d, v31.2d, #{}", 64 - r).unwrap();
            }
        }
        for round in output.rounds() {
            writeln!(k.asm, "ldr q31, [x28, #({{rc}} + {})]", 16 * round).unwrap();
            for [out, x, y, z] in k.chi().into_iter().take(output.lanes(round)) {
                writeln!(k.asm, "bcax v{out}.16b, v{x}.16b, v{z}.16b, v{y}.16b").unwrap();
            }
            let first = k.state[0];
            writeln!(k.asm, "eor v{first}.16b, v{first}.16b, v31.16b").unwrap();
            if round + 1 < constants::RC.len() {
                k.rho_pi(output != Output::State && round == constants::RC.len() - 2);
            }
        }
        if chained {
            let len = output.lanes(constants::RC.len() - 1);
            for (i, reg) in k.state.into_iter().take(len).enumerate() {
                writeln!(k.asm, "str q{reg}, [x28, #{}]", base + 16 * i).unwrap();
            }
            return k.asm;
        }
        // Only lanes 1..3 survive address truncation. Iota affects lane 0.
        for i in 1..=3 {
            let [a, b, c] = [i, i + 1, (i + 2) % 5].map(|j| k.state[j]);
            writeln!(k.asm, "bcax v29.16b, v{a}.16b, v{c}.16b, v{b}.16b").unwrap();
            writeln!(
                k.asm,
                "str q29, [x28, #({{output}} + {})]",
                48 * index + 16 * (i - 1)
            )
            .unwrap();
        }
        k.asm
    }

    fn theta(&mut self) -> [usize; 5] {
        let [a, b, c, d, e, f, _] = self.tmp;
        for x in 0..5 {
            let t = self.tmp[x];
            let [i, j, k] = [x, x + 5, x + 10].map(|i| self.state[i]);
            writeln!(self.asm, "eor3 v{t}.16b, v{i}.16b, v{j}.16b, v{k}.16b").unwrap();
        }
        for x in 0..5 {
            let t = self.tmp[x];
            let [j, k] = [x + 15, x + 20].map(|i| self.state[i]);
            writeln!(self.asm, "eor3 v{t}.16b, v{t}.16b, v{j}.16b, v{k}.16b").unwrap();
        }
        // Compute D0,D2,D4,D1,D3 to reuse C1,C3,C0,C2 in turn.
        for (out, l, r) in [(f, e, b), (b, b, d), (d, d, a), (a, a, c), (c, c, e)] {
            writeln!(self.asm, "rax1 v{out}.2d, v{l}.2d, v{r}.2d").unwrap();
        }
        [f, a, b, c, d]
    }

    fn rho_pi(&mut self, last: bool) {
        let delta = self.theta();
        let prev = self.state;
        for (i, r) in RHO.into_iter().enumerate() {
            if last && pi(i) >= 5 {
                continue;
            }
            let (k, d) = (prev[i], delta[i % 5]);
            if r == 0 {
                writeln!(self.asm, "eor v{k}.16b, v{k}.16b, v{d}.16b").unwrap();
            } else {
                writeln!(self.asm, "xar v{k}.2d, v{k}.2d, v{d}.2d, #{}", 64 - r).unwrap();
            }
            self.state[pi(i)] = k;
        }
    }
}

// x28 points at the block. Leave the platform register x18 and the frame
// pointer x29 alone. x19 may be LLVM's base pointer, so save and restore
// it within the assembly. x30 is an explicit clobber.
impl Kernel<3> {
    fn scalar(slot: usize, output: Output) -> String {
        let chained = output != Output::Address;
        let mut k = Self {
            asm: String::new(),
            state: std::array::from_fn(|i| if i < 18 { i } else { i + 1 }),
            tmp: [26, 27, 30],
        };
        writeln!(k.asm, "str x19, [x28, #({{scratch}} + 16)]").unwrap();
        let base = if chained {
            400 * (slot / 2) + 8 * (slot % 2)
        } else {
            0
        };
        if !chained {
            writeln!(k.asm, "ldr x26, [x28, #({{input}} + {})]", 8 * slot).unwrap();
        }
        for (i, reg) in k.state.into_iter().enumerate() {
            writeln!(k.asm, "ldr x{reg}, [x28, #{}]", base + 16 * i).unwrap();
        }
        if chained {
            k.scalar_round(false);
        } else {
            for (j, r) in counter_rotations() {
                let reg = k.state[j];
                writeln!(k.asm, "eor x{reg}, x{reg}, x26").unwrap();
                k.rotate(reg, r);
            }
        }
        for round in output.rounds() {
            for [out, x, y, z] in k.chi().into_iter().take(output.lanes(round)) {
                writeln!(k.asm, "bic x30, x{z}, x{y}").unwrap();
                writeln!(k.asm, "eor x{out}, x{x}, x30").unwrap();
            }
            let first = k.state[0];
            writeln!(k.asm, "ldr x30, [x28, #({{rc}} + {})]", 16 * round).unwrap();
            writeln!(k.asm, "eor x{first}, x{first}, x30").unwrap();
            if round + 1 < constants::RC.len() {
                k.scalar_round(output != Output::State && round == constants::RC.len() - 2);
            }
        }
        if chained {
            let len = output.lanes(constants::RC.len() - 1);
            for (i, reg) in k.state.into_iter().take(len).enumerate() {
                writeln!(k.asm, "str x{reg}, [x28, #{}]", base + 16 * i).unwrap();
            }
            writeln!(k.asm, "ldr x19, [x28, #({{scratch}} + 16)]").unwrap();
            return k.asm;
        }
        for i in 1..=3 {
            let [a, b, c] = [i, i + 1, (i + 2) % 5].map(|j| k.state[j]);
            writeln!(k.asm, "bic x30, x{c}, x{b}").unwrap();
            writeln!(k.asm, "eor x30, x{a}, x30").unwrap();
            writeln!(
                k.asm,
                "str x30, [x28, #({{output}} + {})]",
                48 * (slot / 2) + 16 * (i - 1) + 8 * (slot % 2)
            )
            .unwrap();
        }
        writeln!(k.asm, "ldr x19, [x28, #({{scratch}} + 16)]").unwrap();
        k.asm
    }

    fn rotate(&mut self, reg: usize, r: u32) {
        if r != 0 {
            writeln!(self.asm, "ror x{reg}, x{reg}, #{}", 64 - r).unwrap();
        }
    }

    fn parity(&mut self, x: usize) {
        let dst = self.tmp[x % 3];
        let mut left = self.state[x];
        for i in (x + 5..25).step_by(5) {
            let right = self.state[i];
            writeln!(self.asm, "eor x{dst}, x{left}, x{right}").unwrap();
            left = dst;
        }
    }

    fn scalar_round(&mut self, last: bool) {
        // Three registers hold a sliding window of column parities.
        // Process columns 1,2,3,4,0. Save C0 and C1 to close the ring.
        for x in 0..3 {
            self.parity(x);
        }
        for x in 0..2 {
            writeln!(
                self.asm,
                "str x{}, [x28, #({{scratch}} + {})]",
                self.tmp[x],
                8 * x
            )
            .unwrap();
        }
        for x in 1..=5 {
            let l = self.tmp[(x - 1) % 3];
            let r = self.tmp[(x + 1) % 3];
            match x {
                1 => (),
                2 | 3 => self.parity(x + 1),
                _ => writeln!(
                    self.asm,
                    "ldr x{r}, [x28, #({{scratch}} + {})]",
                    8 * (x - 4)
                )
                .unwrap(),
            }
            writeln!(self.asm, "eor x{l}, x{l}, x{r}, ror #63").unwrap();
            for i in (x % 5..25).step_by(5) {
                if !last || pi(i) < 5 {
                    let reg = self.state[i];
                    writeln!(self.asm, "eor x{reg}, x{reg}, x{l}").unwrap();
                }
            }
        }
        for (i, reg) in self.state.into_iter().enumerate() {
            if !last || pi(i) < 5 {
                self.rotate(reg, RHO[i]);
                self.state[pi(i)] = reg;
            }
        }
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/keccak/constants.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("eight.s"), generate(Output::Address)).unwrap();
    fs::write(out.join("digest.s"), generate(Output::Digest)).unwrap();
    fs::write(out.join("permute.s"), generate(Output::State)).unwrap();
}

fn generate(output: Output) -> String {
    let paired = Kernel::pair(0, output) + &Kernel::pair(1, output) + &Kernel::pair(2, output);
    let scalar = Kernel::scalar(6, output) + &Kernel::scalar(7, output);
    let v: Vec<_> = paired.lines().collect();
    let s: Vec<_> = scalar.lines().collect();
    // Keep the integer and vector pipelines busy together. Scale by the
    // instruction counts so both streams finish at about the same time.
    let mut asm = String::new();
    for i in (0..v.len()).step_by(8) {
        let end = (i + 8).min(v.len());
        let chunk = &s[i * s.len() / v.len()..end * s.len() / v.len()];
        for line in v[i..end].iter().chain(chunk) {
            writeln!(asm, "{line}").unwrap();
        }
    }
    asm
}
