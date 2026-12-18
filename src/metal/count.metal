    // Count whole bytes only. If we tie the current lead we can still
    // win on connected runs or edges, so keep equality here.
    uint a = zero_bytes((x.x | x.y) >> 16) & 0xffffu;
    uint b = zero_bytes(y.x | y.y);
    uint c = zero_bytes(z.x | z.y);
    uint total = popcount(a) + popcount(b) + popcount(c);
    if (total >= max(minimum, p.floor >> 18)) {
        // Only the highest count within this SIMD group can win. A
        // position bitset retains all ties. One slot per group suffices.
        uint top = simd_max(total);
        uint mask = simd_or(total == top ? (1u << (tid & 31u)) : 0u);
        if (simd_is_first()) {
            uint slot = atomic_fetch_add_explicit(out, 1u, memory_order_relaxed);
            atomic_store_explicit(out + 1 + 2*slot, (top << 27) | (tid >> 5), memory_order_relaxed);
            atomic_store_explicit(out + 2 + 2*slot, mask, memory_order_relaxed);
        }
    }
