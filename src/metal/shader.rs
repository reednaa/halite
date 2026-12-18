use crate::{
    Goal,
    goal::Filter,
    keccak::{RATE, RC, RHO, counter_rotations, pi},
};
use std::fmt::Write;

pub(super) fn split(v: u64) -> [u32; 2] {
    let mut lane = [0; 2];
    for bit in 0..64 {
        lane[bit % 2] |= (((v >> bit) & 1) as u32) << (bit / 2);
    }
    lane
}

fn literal(v: u64) -> String {
    let [a, b] = split(v);
    format!("Lane(0x{a:08x}u,0x{b:08x}u)")
}

fn test(f: &Filter) -> String {
    let pieces = ["x", "y", "z"]
        .into_iter()
        .enumerate()
        .filter_map(|(i, name)| {
            if f.mask[i] == 0 {
                return None;
            }
            Some(format!(
                "all(({name} & {}) == {})",
                literal(f.mask[i]),
                literal(f.value[i])
            ))
        })
        .collect::<Vec<_>>();
    format!("({})", pieces.join(" && "))
}

/// Named variables avoid a dynamically indexed, thread-local 25-lane array.
/// The Metal compiler can keep both halves of every lane in registers.
pub(super) fn source(goal: &Goal, offset: Option<usize>, create3: bool) -> String {
    let mut select = String::new();
    if let Some(prefix) = goal.ranked_prefix() {
        if let Some(filter) = goal.filters().first() {
            writeln!(select, "if ({}) {{", test(filter)).unwrap();
        }
        if goal.is_leading() {
            leading(&mut select, prefix.len());
        } else {
            // Without a prefix the host can supply a zero-score fallback.
            let minimum = u32::from(prefix.is_empty());
            writeln!(select, "uint minimum = {minimum}u;").unwrap();
            select.push_str(include_str!("count.metal"));
        }
        if !prefix.is_empty() {
            select.push('}');
        }
    } else {
        let check = pattern(&mut select, goal);
        // Offset 0 is the best. u32::MAX is the initial "no match" value.
        // Even if all 32 threads match, just one performs the atomic.
        writeln!(select, "if ({check}) {{").unwrap();
        select.push_str(
            "uint first = simd_min(tid);
             if (simd_is_first()) atomic_fetch_min_explicit(out, first, memory_order_relaxed);
             }",
        );
    }
    // One round per loop keeps code size down when the shader contains
    // several permutations. The original single-hash shader prefers three.
    let unroll = if offset.is_none() && !create3 {
        "3"
    } else {
        "1"
    };
    let (theta, body) = round();
    include_str!("miner.metal")
        .replace("/* ROUND_CONSTANTS */", &RC.map(literal).join(",\n"))
        .replace("/* HASH */", &hash(offset, create3))
        .replace("/* UNROLL */", unroll)
        .replace("/* THETA */", &theta)
        .replace("/* RHO_PI_CHI */", &body)
        .replace("/* SELECT */", &select)
}

// Generate only the stages used by this factory. Each thread keeps
// intermediate digests in the even/odd planes, with no buffer round trip.
fn hash(offset: Option<usize>, create3: bool) -> String {
    let mut code = String::new();
    if let Some(offset) = offset {
        code.push_str("Lane w; { Lane delta = interleave(p.start + tid);\n");
        for i in 0..25 {
            writeln!(code, "Lane a{i} = p.base[{i}];").unwrap();
        }
        // The four counter bytes use 16 bits per plane. At most two
        // lanes change. A full rate block needs a fresh padding block.
        let lane = offset / 8;
        let shift = (offset % 8) * 4;
        writeln!(code, "a{lane} ^= delta << {shift}u;").unwrap();
        if shift > 16 && lane < 16 {
            writeln!(code, "a{} ^= delta >> {}u;", lane + 1, 32 - shift).unwrap();
        }
        if offset + 4 >= RATE {
            rounds(&mut code, 0, 24);
            let tail = offset + 4 - RATE;
            writeln!(
                code,
                "a0 ^= (delta >> {}u) ^ {};",
                16 - 4 * tail,
                literal(1 << (8 * tail))
            )
            .unwrap();
            writeln!(code, "a16 ^= {};", literal(1 << 63)).unwrap();
        }
        digest(&mut code, false, true);

        // ff || deployer || derived salt || init-code hash. The salt
        // begins at byte 21, or bit 20 in each plane of lane 2.
        let mut input: [String; 25] = std::array::from_fn(|i| match i {
            0..=10 => format!("p.fixedInput[{i}]"),
            16 => literal(1 << 63),
            _ => "Lane(0u)".into(),
        });
        input[2].push_str(" | (w << 20u)");
        input[3] = "(w >> 12u) | (x << 20u)".into();
        input[4] = "(x >> 12u) | (y << 20u)".into();
        input[5] = "(y >> 12u) | (z << 20u)".into();
        input[6].push_str(" | (z >> 12u)");
        block(&mut code, input);
    } else {
        code.push_str("{ Lane delta = interleave(p.start + tid) << 4u;\n");
        code.push_str(&first_round());
        digest(&mut code, true, false);
    }
    if create3 {
        // d6 94 || proxy || 01 followed by the Keccak domain and pad.
        let mut input: [String; 25] = std::array::from_fn(|_| "Lane(0u)".into());
        input[0] = format!("{} | ((x >> 8u) & 0xffff00u) | (y << 24u)", literal(0x94d6));
        input[1] = "(y >> 8u) | (z << 24u)".into();
        input[2] = format!("(z >> 8u) | {}", literal(0x0101_0000_0000_0000));
        input[16] = literal(1 << 63);
        block(&mut code, input);
    }
    code
}

fn block(code: &mut String, input: [String; 25]) {
    code.push_str("{\n");
    for (i, expr) in input.iter().enumerate() {
        writeln!(code, "Lane a{i} = {expr};").unwrap();
    }
    digest(code, false, false);
}

fn rounds(code: &mut String, start: u32, end: u32) {
    writeln!(
        code,
        "
    #pragma clang loop unroll_count(/* UNROLL */)
    for (uint round = {start}; round < {end}; ++round) {{
        /* THETA */
        /* RHO_PI_CHI */
        a0 ^= rc[round];
    }}"
    )
    .unwrap();
}

fn digest(code: &mut String, prepared: bool, full: bool) {
    // Pull the first round out of the loop so the compiler can fold
    // the many zero lanes of CREATE2 and RLP inputs.
    if !prepared {
        code.push_str("{ /* THETA */ /* RHO_PI_CHI */ }\n");
    }
    code.push_str("a0 ^= rc[0];\n");
    rounds(code, 1, 23);
    // The final chi needs only row zero. Salt hashes also need lane
    // zero and its iota. Address hashes discard it.
    code.push_str(
        "
    /* THETA */
    Lane b0 = a0 ^ Lane(d0x, d0y);
    Lane b1 = rol<44>(a6 ^ Lane(d1x, d1y));
    Lane b2 = rol<43>(a12 ^ Lane(d2x, d2y));
    Lane b3 = rol<21>(a18 ^ Lane(d3x, d3y));
    Lane b4 = rol<14>(a24 ^ Lane(d4x, d4y));
    x = b1 ^ (~b2 & b3);
    y = b2 ^ (~b3 & b4);
    z = b3 ^ (~b4 & b0);
    ",
    );
    if full {
        code.push_str("w = b0 ^ (~b1 & b2) ^ rc[23];\n");
    }
    code.push_str("}\n");
}

fn pattern(code: &mut String, goal: &Goal) -> String {
    // Compare up to four digits at all positions with packed operations.
    // For longer patterns only a small fraction of threads need the full
    // masks. Near address length there are few possible starts anyway.
    if let Some(text) = goal.inclusion().filter(|s| s.len() <= 32) {
        let prefix = &text[..text.len().min(4)];
        let even = window(prefix, 0);
        let odd = window(prefix, 1);
        writeln!(
            code,
            "uint3 ex = uint3(x.x, y.x, z.x);
            uint3 oy = uint3(x.y, y.y, z.y);
            bool hit = any(({even} | {odd}) != uint3(0u));"
        )
        .unwrap();
        if prefix.len() == text.len() {
            return "hit".into();
        }
        writeln!(code, "if (!hit) return;").unwrap();
    }
    goal.filters()
        .iter()
        .map(test)
        .collect::<Vec<_>>()
        .join(" ||\n")
}

// One nibble in each plane represents one original byte. XOR with the
// repeated pattern byte and OR both planes. A start matches iff all
// participating bytes have zero mismatch in its nibble.
fn window(text: &str, start: usize) -> String {
    let mut f = Filter::default();
    f.put(start, text).unwrap();
    let bytes = (start + text.len()).div_ceil(2);
    let mut parts = Vec::new();
    for i in 0..bytes {
        let repeat = |v: u64| split(((v >> (32 + 8 * i)) & 255) * 0x0101_0101_0101_0101);
        let [x, y] = repeat(f.value[0]);
        let mask = repeat(f.mask[0])[0];
        let diff = format!("(((ex ^ {x}u) | (oy ^ {y}u)) & {mask}u)");
        parts.push(if i == 0 {
            diff
        } else {
            format!("ahead<{i}>({diff})")
        });
    }
    // Ignore lane 1's low half and starts too close to the end.
    let last = u32::MAX >> (4 * (bytes - 1));
    format!(
        "(zero_bytes({}) & uint3(0xffff0000u, 0xffffffffu, {last}u))",
        parts.join(" | ")
    )
}

fn leading(code: &mut String, start: usize) {
    // OR the bit planes, then swap the two 2-bit digits in each byte
    // into display order. Each pair of trailing zero bits is one digit.
    writeln!(code, "uint end = 40u;").unwrap();
    for (name, base, limit) in [("x", 0, 8), ("y", 8, 24), ("z", 24, 40)] {
        if start >= limit {
            continue;
        }
        let offset = start.max(base);
        let shift = 2 * (offset - base) + if base == 0 { 16 } else { 0 };
        writeln!(
            code,
            "{{
            uint v = {name}.x | {name}.y;
            uint digits = (((v & 0x33333333u) << 2) | ((v & 0xccccccccu) >> 2)) >> {shift}u;
            if (digits != 0u) end = min(end, {offset}u + ctz(digits)/2u);
        }}"
        )
        .unwrap();
    }
    writeln!(code, "uint run = end - {start}u;").unwrap();
    code.push_str(
        "
        if (run >= p.floor) {
            uint top = simd_max(run);
            uint first = simd_min(run == top ? tid : 0xffffffffu);
            if (simd_is_first()) {
                atomic_fetch_min_explicit(out + top, first, memory_order_relaxed);
            }
        }",
    );
}

fn neighbors(i: usize) -> [usize; 2] {
    let row = i / 5 * 5;
    [row + (i + 1) % 5, row + (i + 2) % 5]
}

fn first_round() -> String {
    let mut code = String::new();
    let mut input: [String; 25] = std::array::from_fn(|i| format!("p.base[{i}]"));
    // prepare() already absorbed the static part through theta, rho and pi.
    for (j, shift) in counter_rotations() {
        write!(input[j], " ^ rol<{shift}>(delta)").unwrap();
    }
    for (i, s) in input.iter().enumerate() {
        writeln!(code, "Lane i{i} = {s};").unwrap();
    }
    for i in 0..25 {
        let [j, k] = neighbors(i);
        writeln!(code, "Lane a{i} = i{i} ^ (~i{j} & i{k});").unwrap();
    }
    code
}

// For an odd rotation the even output plane gets the old odd bits
// rotated by ceil(n/2). The odd plane gets the old even bits by floor(n/2).
fn rotate(plane: usize, n: u32, operand: impl FnOnce(char) -> String) -> String {
    let from = ['x', 'y'][plane ^ (n as usize & 1)];
    let val = operand(from);
    let shift = (n + u32::from(plane == 0)) / 2 % 32;
    if shift == 0 {
        val
    } else {
        format!("rol32({val}, {shift}u)")
    }
}

fn round() -> (String, String) {
    let mut theta = String::new();
    let mut delta = String::new();
    let mut rho_pi = String::new();
    let mut chi = String::new();
    for (plane, p) in ['x', 'y'].into_iter().enumerate() {
        for i in 0..5 {
            let [a, b, c, d, e] = [i, i + 5, i + 10, i + 15, i + 20].map(|k| format!("a{k}.{p}"));
            writeln!(theta, "uint c{i}{p} = {a} ^ {b} ^ {c} ^ {d} ^ {e};").unwrap();
        }
        for i in 0..5 {
            let a = (i + 4) % 5;
            let b = rotate(plane, 1, |q| format!("c{}{q}", (i + 1) % 5));
            writeln!(delta, "uint d{i}{p} = c{a}{p} ^ {b};").unwrap();
        }
        // Descending lane order measured slightly faster on the M1 Pro.
        for (i, r) in RHO.into_iter().enumerate().rev() {
            let b = pi(i);
            let value = rotate(plane, r, |q| format!("a{i}.{q} ^ d{}{q}", i % 5));
            writeln!(rho_pi, "uint b{b}{p} = {value};").unwrap();
        }
        for i in (0..25).rev() {
            let [j, k] = neighbors(i);
            writeln!(chi, "a{i}.{p} = b{i}{p} ^ (~b{j}{p} & b{k}{p});").unwrap();
        }
    }
    theta.push_str(&delta);
    rho_pi.push_str(&chi);
    (theta, rho_pi)
}
