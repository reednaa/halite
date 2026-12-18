pub const RC: [u64; 24] = [
    0x0000000000000001,
    0x0000000000008082,
    0x800000000000808a,
    0x8000000080008000,
    0x000000000000808b,
    0x0000000080000001,
    0x8000000080008081,
    0x8000000000008009,
    0x000000000000008a,
    0x0000000000000088,
    0x0000000080008009,
    0x000000008000000a,
    0x000000008000808b,
    0x800000000000008b,
    0x8000000000008089,
    0x8000000000008003,
    0x8000000000008002,
    0x8000000000000080,
    0x000000000000800a,
    0x800000008000000a,
    0x8000000080008081,
    0x8000000000008080,
    0x0000000080000001,
    0x8000000080008008,
];

pub const RHO: [u32; 25] = [
    0, 1, 62, 28, 27, 36, 44, 6, 55, 20, 3, 10, 43, 25, 39, 41, 45, 15, 21, 8, 18, 2, 61, 56, 14,
];

pub const fn pi(i: usize) -> usize {
    let (x, y) = (i % 5, i / 5);
    y + 5 * ((2 * x + 3 * y) % 5)
}

/// (Destination lane, left rotation) for each copy of the variable low
/// counter before the first chi step. Lane 6 contributes directly and
/// through theta to columns 0 (rotated one extra bit) and 2.
pub fn counter_rotations() -> impl Iterator<Item = (usize, u32)> {
    RHO.into_iter()
        .enumerate()
        .filter(|&(i, _)| matches!(i % 5, 0 | 2) || i == 6)
        .map(|(i, r)| (pi(i), r + u32::from(i % 5 == 0)))
}
