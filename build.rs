//! Keep the two independent Keccak states in the 32 NEON registers across
//! all 24 rounds. A register map changes at build time instead of moving
//! values at run time when pi permutes the lanes.
#[path = "src/keccak/constants.rs"]
mod constants;

use constants::{RHO, pi};
use std::{env, fmt::Write, fs, path::PathBuf};

struct Kernel {
    asm: String,
    // Register numbers of the 25 lanes and seven available temporaries.
    state: [usize; 25],
    tmp: [usize; 7],
}

impl Kernel {
    fn new() -> Self {
        Self {
            asm: String::new(),
            state: std::array::from_fn(|i| i),
            tmp: std::array::from_fn(|i| 25 + i),
        }
    }

    fn start(&mut self) {
        // Load the prepared constant for each lane. The two candidate
        // counters are already in v31, byte-swapped and shifted into place.
        for i in (0..24).step_by(2) {
            writeln!(self.asm, "ldp q{i}, q{}, [{{base}}, #{}]", i + 1, 16 * i).unwrap();
        }
        writeln!(self.asm, "ldr q24, [{{base}}, #384]").unwrap();
        for (i, r) in RHO.into_iter().enumerate() {
            if i % 5 == 0 || i % 5 == 2 || i == 6 {
                let k = pi(i);
                let rot = 64 - r - u32::from(i % 5 == 0);
                writeln!(self.asm, "xar v{k}.2d, v{k}.2d, v31.2d, #{rot}").unwrap();
            }
        }
        self.chi(0);
    }

    fn chi(&mut self, round: usize) {
        // Two scratch registers let us overwrite cells 2..4 just after
        // their last use. The old cells 0 and 1 become the next scratch.
        writeln!(self.asm, "ldr q31, [{{rc}}, #{}]", 16 * round).unwrap();
        for start in (0..25).step_by(5) {
            let [a, b, c, d, e]: [usize; 5] = self.state[start..start + 5].try_into().unwrap();
            self.state[start] = self.tmp[0];
            self.state[start + 1] = self.tmp[1];
            for (out, x, y, z) in [
                (self.tmp[0], a, b, c),
                (self.tmp[1], b, c, d),
                (c, c, d, e),
                (d, d, e, a),
                (e, e, a, b),
            ] {
                writeln!(self.asm, "bcax v{out}.16b, v{x}.16b, v{z}.16b, v{y}.16b").unwrap();
            }
            self.tmp[0] = a;
            self.tmp[1] = b;
        }
        let first = self.state[0];
        writeln!(self.asm, "eor v{first}.16b, v{first}.16b, v31.16b").unwrap();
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

    fn finish(mut self) -> String {
        self.start();
        for i in 1..constants::RC.len() - 1 {
            self.rho_pi(false);
            self.chi(i);
        }
        self.rho_pi(true);
        // Only lanes 1..3 are needed, and iota touches lane 0 only.
        for i in 1..=3 {
            let [a, b, c] = [i, i + 1, (i + 2) % 5].map(|j| self.state[j]);
            writeln!(
                self.asm,
                "bcax v{}.16b, v{a}.16b, v{c}.16b, v{b}.16b",
                28 + i
            )
            .unwrap();
        }
        self.asm
    }
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/keccak/constants.rs");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("pair.s"), Kernel::new().finish()).unwrap();
}
