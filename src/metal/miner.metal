#include <metal_stdlib>
using namespace metal;

// A 64-bit lane is split into even bits (x) and odd bits (y). An odd
// rotation swaps the two planes before rotating them separately.
typedef uint2 Lane;
struct Params {
    Lane base[25];
    uint start;
    uint floor;
    uint auditOffset;
    uint reserved;
};

constant Lane rc[24] = { /* ROUND_CONSTANTS */ };

// Duplicate the plane, then take a 32-bit window at the desired offset.
// On the M1 Pro this runs faster than rotate(x, n) in the round loop.
// The shift count is in 1..32, including the case of no rotation.
inline uint rol32(uint x, uint n) {
    return uint(as_type<ulong>(uint2(x)) >> (32u - n));
}

template<uint n>
inline Lane rol(Lane a) {
    Lane t = (n & 1u) ? a.yx : a;
    return Lane(rol32(t.x, (n + 1u) >> 1), rol32(t.y, n >> 1));
}

inline Lane interleave(uint counter) {
    // The counter occupies bytes 1..5 of lane 6 in big endian.
    uint x = ((counter & 0xffu) << 24) | ((counter & 0xff00u) << 8)
           | ((counter >> 8) & 0xff00u) | (counter >> 24);
    Lane t = Lane(x,x >> 1) & 0x55555555u;
    t = (t | (t >> 1)) & 0x33333333u;
    t = (t | (t >> 2)) & 0x0f0f0f0fu;
    t = (t | (t >> 4)) & 0x00ff00ffu;
    return ((t | (t >> 8)) & 0x0000ffffu) << 4;
}

// One nibble after ORing a lane's two halves represents one address byte.
// Leave exactly the top bit of each zero nibble set. No borrow between nibbles.
template<typename T>
inline T zero_bytes(T v) {
    return ~(((v & 0x77777777u) + 0x77777777u) | v | 0x77777777u);
}

// Align a later byte with each possible start, carrying nibbles
// from the next Keccak lane into the high end of the previous one.
template<uint bytes>
inline uint3 ahead(uint3 v) {
    return (v >> (4u*bytes)) | (uint3(v.yz,0u) << (32u-4u*bytes));
}

kernel void search(constant Params &p [[buffer(0)]],
                   device atomic_uint *out [[buffer(1)]],
                   uint tid [[thread_position_in_grid]]) {

    Lane delta = interleave(p.start + tid);
    /* FIRST_ROUND */
    a0 ^= rc[0];

    #pragma clang loop unroll_count(3)
    for (uint round = 1; round < 23; ++round) {
        /* THETA */
        /* RHO_PI_CHI */
        a0 ^= rc[round];
    }

    // Only 20 bytes from lanes 1, 2, 3 survive address truncation.
    // The final iota touches only lane 0 and can be omitted.
    /* THETA */
    Lane b0 = a0 ^ Lane(d0x, d0y);
    Lane b1 = rol<44>(a6 ^ Lane(d1x, d1y));
    Lane b2 = rol<43>(a12 ^ Lane(d2x, d2y));
    Lane b3 = rol<21>(a18 ^ Lane(d3x, d3y));
    Lane b4 = rol<14>(a24 ^ Lane(d4x, d4y));
    Lane x = b1 ^ (~b2 & b3);
    Lane y = b2 ^ (~b3 & b4);
    Lane z = b3 ^ (~b4 & b0);
    // During startup only, expose the same lanes consumed by the
    // specialised matcher. Leave its normal result area untouched.
    if (p.auditOffset != 0u) {
        device atomic_uint *dst = out + p.auditOffset + 6u * tid;
        atomic_store_explicit(dst, x.x >> 16, memory_order_relaxed);
        atomic_store_explicit(dst + 1, x.y >> 16, memory_order_relaxed);
        atomic_store_explicit(dst + 2, y.x, memory_order_relaxed);
        atomic_store_explicit(dst + 3, y.y, memory_order_relaxed);
        atomic_store_explicit(dst + 4, z.x, memory_order_relaxed);
        atomic_store_explicit(dst + 5, z.y, memory_order_relaxed);
    }
    /* SELECT */
}
