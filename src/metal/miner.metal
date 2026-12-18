#include <metal_stdlib>
using namespace metal;

// A 64-bit lane is split into even bits (x) and odd bits (y). An odd
// rotation swaps halves. Both halves can use native 32-bit rotates.
typedef uint2 Lane;
struct Params {
    Lane base[25];
    uint start;
    uint floor;
};

constant Lane rc[24] = { /* ROUND_CONSTANTS */ };

template<uint n>
inline Lane rol(Lane a) {
    if (n & 1u) return rotate(a.yx, Lane((n + 1u) >> 1, n >> 1));
    return rotate(a, Lane(n >> 1));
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
inline uint zero_bytes(uint v) {
    return ~(((v & 0x77777777u) + 0x77777777u) | v | 0x77777777u);
}

kernel void search(constant Params &p [[buffer(0)]],
                   device atomic_uint *out [[buffer(1)]],
                   uint tid [[thread_position_in_grid]]) {

    Lane delta = interleave(p.start + tid);
    /* FIRST_ROUND */
    a0 ^= rc[0];

    #pragma clang loop unroll_count(2)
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
    /* SELECT */
}
