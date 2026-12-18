# Halite optimisations

**Result** — Sustained **412.91 million CREATE2 salts/s** over 12 minutes on the M1 Pro, above the 400 million/s target. The saved original averaged 358.48 million/s under the same workload.

**Selected settings** — Eight salts per CPU loop, one worker per logical core, interleaved Metal bit planes, wide shifts, three rounds per loop, 128 threads per group and four commands of up to 2,097,152 salts each.

Rates are in MH/s (millions of completed salts per second). Compare results within each experiment. Temperature and background load changed between experiments.

## Sustained throughput

- **Combined gain of 54.43 MH/s (+15.2%).** Back-to-back 720-second runs on AC, original first. The selected build checked 39,194,460,160 additional salts. Both returned the same winning salt and address. Per-device rates use the same elapsed time. First and last four-minute rates are estimates from five-second progress samples. All 285 thermal samples were fair.

  | Build | Elapsed (s) | Completed salts | CPU | Metal | Combined | First 4 min | Last 4 min | Thermal state |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
  | Original | 720.006 | 258,109,276,160 | 90.61 | 267.87 | 358.48 | 370.61 | 353.40 | Fair |
  | Selected | 720.023 | 297,303,736,320 | 101.89 | 311.02 | **412.91** | 414.04 | 410.78 | Fair |

- **Selected release.** Three 30-second trials per backend in shuffled order, followed by a single 20-second combined search for `deadbeef` anywhere in the address. macOS reported a fair thermal state at the end of every run.

  | Search | Trial 1 | Trial 2 | Trial 3 | Median |
  | --- | ---: | ---: | ---: | ---: |
  | CPU, most zeros | 135.09 | 139.18 | 138.93 | 138.93 |
  | Metal, most zeros | 326.15 | 324.06 | 325.08 | 325.08 |
  | Combined, most zeros | 423.07 | 422.94 | 434.72 | **423.07** |
  | Combined, contains `deadbeef` | 419.39 | | | |

- **Historical measurements.** The original 30-second runs reached 107.58 on CPU, 296.48 on Metal and 368.33 combined. Combined inclusion of `deadbeef` reached 366.12 over 20 seconds. An earlier build averaged 353.58 combined over five minutes.
- **Control rerun.** The unchanged binary reached 104.69 on CPU, 295.05 on Metal and 391.00 combined (110.77 CPU and 280.23 Metal) in separate 30-second runs. Thermal state ended nominal.
- **Inconclusive under CPU contention.** Unrelated compiler jobs overlapped five combined trials of 2³¹ salts. The five-salt kernel ranged from 331.66 to 415.51, median 380.26. The original ranged from 338.18 to 377.85, median 349.19. Excluded from sustained comparisons.

## CPU hashing

Both backends precompute the constant part of the first Keccak round and calculate only the required output lanes in the last round.

- **Keep eight salts per loop.** Overlap three NEON pairs with two scalar Keccak states. The eight-salt kernel fills both halves of the last output vector and divides the CPU batch evenly. It beat five salts in all five combined trials at nominal thermal state. Combined rates ranged from 399.32 to 412.99.

  | Workload | Salts per trial | Five salts | Eight salts |
  | --- | ---: | ---: | ---: |
  | One worker | 67,108,864 | 17.43 | 18.51 |
  | Ten workers | 805,306,368 | 141.41 | 149.34 |
  | CPU + Metal | 3,221,225,472 | 395.65 | 401.97 |

- **Keep the kernel in a separate function.** Forced inlining emitted two copies of the assembly, each 10,674 instructions with no stack accesses inside the generated code. A separate function saves 49,472 bytes at similar speed. Sixteen salts need a wider sum for up to 320 zero bytes and showed no combined gain. Five trials per cell, using 2²⁶, 2²⁹ and 2³¹ salts respectively. The combined runs used ten workers and two 2²²-salt commands at fair thermal state.

  | Loop | Binary bytes | One worker | Ten workers | CPU + Metal |
  | --- | ---: | ---: | ---: | ---: |
  | Original | 1,544,192 | 14.12 | 114.57 | 377.35 |
  | Eight, inline | 1,642,720 | 18.42 | 148.34 | 388.39 |
  | Eight, separate | 1,593,248 | 18.34 | 148.78 | 388.65 |
  | Sixteen, inline | 1,725,280 | 18.23 | 148.94 | 388.20 |
  | Sixteen, separate | 1,642,784 | 18.18 | 147.94 | 388.12 |

- **Keep explicit scalar rotations.** Tried one to three vector pairs per scalar state, explicit and folded rotations, and chunks of 1, 4, 8 or 16 vector instructions. Two pairs and eight-instruction chunks reached 17.31 with one worker and 132.61 with ten in isolation. Save two scalar column parities and keep the vector states in registers.
- **Superseded five-salt kernel.** The first full-miner comparison of two pairs plus one scalar against the original gave 14.14 → 17.30 with one worker over 2²⁶ salts and 112.53 → 139.78 with ten over 2²⁹. Five trials each.
- **Wider kernels.** Tested 48 combinations of 1/1, 2/1, 3/2, 4/3, 5/3, 5/4, 6/4 or 4/2 pairs/scalars, two rotation strategies and chunks of 1, 8 or 16 instructions. All passed the address check. With explicit rotations and eight-instruction chunks, 2/1, 3/2 and 6/4 gave 17.61, 18.48 and 18.50 on one worker (five trials) and 136.19, 139.45 and 145.37 on ten (three trials). Folded rotations lost again.
- **Discard paired-only rescheduling.** Screened 38 schedules varying parity order, rotations, iota placement and constant loads. Best single-worker result was 14.04 vs 13.88. Reversed chi and early rho/chi fusion overwrote live values. Excluded both from timings.

## Metal hashing

Before joining a search, the compiled Metal pipeline returns 32 sample addresses and its selected result for comparison with independent CPU calculations. This check runs outside the allocated search ranges and contributes no attempts. A failure disables Metal in `auto` mode and stops runs that require Metal.

### Rotation and loop length

- **Keep wide shifts and three rounds per iteration.** Duplicate each interleaved 32-bit plane into both halves of a 64-bit word. Shift right and take the low half to rotate. All five Metal runs with three rounds beat the best two-round run. The combined advantage over two rounds was small. The total gain over the original was 42.75 MH/s (+10.9%). These combined trials lasted about five seconds each and ended at nominal thermal state. All builds used the original dispatch settings.

  | Build | Metal, 2³⁰ salts | CPU + Metal, 2³¹ salts |
  | --- | ---: | ---: |
  | Original | 292.64 | 391.38 |
  | Eight salts, native rotate | 292.92 | 406.39 |
  | Eight salts, wide shift, two rounds | 320.81 | 433.05 |
  | Eight salts, wide shift, three rounds | 322.36 | 434.13 |

- **Apply the shift in every round.** Over 2²⁹ salts, native rotate reached 293.08. Wide shifts in rho alone reached 313.12, all middle-round rotations 317.38 and all rounds 320.34. Reinterpreting `uint2(x)` as `ulong` worked best. Explicit duplication, left shift then truncation, and an inline expression reached 319.30, 319.24 and 317.48. Constructing the word with shifts and OR or multiplication dropped to 147.30 and 147.45.
- **Retest unrolling when changing the rotation.** Two rounds won with native rotate, three with the wide shift. Each sweep used 2²⁹ salts. An empty cell means unmeasured.

  | Rotation | 1 | 2 | 3 | 4 | 5 | 6 | 8 | 11 | 22 |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
  | Native | 287.81 | 292.96 | 266.27 | 266.51 | 255.12 | 255.04 | 245.63 | 239.25 | 241.08 |
  | Wide | 318.48 | 320.34 | 322.27 | 307.46 | | 280.08 | | 270.43 | 285.41 |
  | Wide, reversed bits | 317.30 | 317.06 | 313.78 | 300.68 | | 288.00 | | 276.94 | 285.79 |

- **Discard bit reversal and bit-field rotations.** In the initial 402,653,184-salt screen, wide shifts beat every native control. Reversing the bit order added little and lost in the longer sweep above.

  | Plane order | Native | Native, one round | Two `insert_bits` forms | `extract_bits` | Wide shift |
  | --- | ---: | ---: | ---: | ---: | ---: |
  | Normal | 291.83 | 286.94 | 287.75 / 289.68 | 290.74 | 316.23 |
  | Reversed | 286.05 | 279.95 | 290.03 / 290.05 | 289.38 | 317.63 |

### Lane layout, scheduling and constants

- **Keep two 32-bit planes for even and odd bits.** Low/high halves peaked at 282.29 with wide shifts, 227.98 with vector shifts, 226.53 with native `ulong` and 223.71 with scalar shifts. Interleaved control reached 297.29. Tested unroll factors 1, 2 and 4 over 402,653,184 salts.
- **Discard four 16-bit planes.** At unroll factors 1 / 2 / 4 over 2²⁸ salts, `ushort4` rotations gave 166.55 / 148.08 / 140.57 and scalar shifts gave 167.01 / 153.97 / 140.26 vs 288.04 for two planes. Integer promotion made scalar rotate ambiguous. Explicit `ushort` casts on both operands fixed compilation and gave 166.78 / 149.68 / 140.24 vs 291.66.
- **Keep descending lane order.** Screened 44 variants of lane and plane order, shift operators and compiler thread limits over 402,653,184 salts. The best overall was 295.42 vs 294.24. Column, pi and inverse-pi schedules, grouping planes by source, interleaving planes and reversing plane or parity order gave no repeatable advantage.
- **Discard recombining two 32-bit shifts.** OR, XOR and addition gave 294.13, 292.54 and 292.29 vs 294.24 for native rotate.
- **Avoid forcing compiler thread limits.** With native rotate, the pipeline reported 512. Limits of 64, 128, 256, 384 and 512 gave 289.67, 293.92, 294.54, 295.42 and 293.47. At 576, 640, 768 and 1024 the rates fell to 273.21, 225.19, 96.57 and 49.41. The limit is an indirect indicator of register pressure, separate from dispatch size. Place `[[max_total_threads_per_threadgroup(N)]]` before `kernel`. The compiler rejected it after the parameter list.
- **Keep the round-constant table.** Over 2²⁹ salts the original table reached 294.70. Manual two-round expansion gave 285.28, compact high-plane constants 285.19, `uint4` loads 281.94, rolling masks 273.87 and reconstructing constants from bit masks 268.82. One-round versions also lost.
- **Keep chi as XOR with a complemented AND.** Complemented OR and swapped AND operands gave 278.55 and 291.78 in normal order, 279.74 and 288.14 in reverse. Metal rejected `bitselect`. Two explicit mask selections gave 220.43 and 208.48 vs 291.36 in normal order, 220.81 and 205.55 vs 289.17 in reverse.
- **Discard lane complementing.** Searched all 25-bit masks for low inversion counts. Tried 12 chi forms across `0x121106`, `0x114121`, `0x424182`, `0x4048c`, `0x4a301` and `0x146311`. The best, `0x424182` with shared inversions, reached 321.36 vs 320.29 over 2²⁹ salts. A 0.33% gap did not justify carrying inverted lanes across rounds.

## Pattern matching

- **Keep the short NEON matcher.** Compare both digit alignments in parallel, including windows across lanes. Trials covered 201,326,592 salts. CPU availability varied.
- **Keep the two-word NEON prefilter for five or more digits.** Every possible alignment contains one of two complete byte pairs. Verify survivors with full masks. The original CPU reached 113.20 for five digits and 112.65 for eight, compared with 82.61 for four using the old mask scan.
- **Keep packed Metal comparisons.** Resolve one to four digits exactly. Prefilter five to 32 digits and use direct masks above 32. Over 402,653,184 salts, a five-digit pattern reached 290.21 using four initial digits vs 278.61 using three, 281.73 using five, 283.50 using a looser pair of byte windows and 279.73 with the original masks. The table shows the full-miner comparison with 2²⁹ salts on Metal, before wide shifts.

  | Digits | CPU before | CPU after | Metal before | Metal after |
  | ---: | ---: | ---: | ---: | ---: |
  | 1 | 101.56 | 120.11 | 275.91 | 286.54 |
  | 2 | 90.11 | 115.49 | 281.05 | 283.71 |
  | 3 | 84.28 | 114.75 | 281.22 | 284.60 |
  | 4 | 87.82 | 124.87 | 281.39 | 284.05 |
  | 5 | | | 283.08 | 291.60 |
  | 8 | | | 278.01 | 289.03 |
  | 16 | | | 278.45 | 288.80 |
  | 28 | | | 276.36 | 280.80 |
  | 31 | | | 278.58 | 284.59 |
  | 32 | | | 281.14 | 285.40 |
  | 33 | | | 280.56 | 279.61 |
  | 40 | | | 288.16 | 288.35 |

- **Combined modes with the selected defaults.** Three trials of 2²⁹ salts per goal. Each trial took roughly 1–2 seconds. CPU availability varied sharply during some inclusion trials. Use the ranges to judge that variation.

  | Goal | Median | Range |
  | --- | ---: | ---: |
  | Most zero bytes | 445.68 | 409.3–449.3 |
  | Most leading zero digits | 426.88 | 404.4–428.5 |
  | Prefix `b17c01` | 430.71 | 425.0–433.3 |
  | Postfix `b17c01` | 431.48 | 415.5–434.2 |
  | Prefix `b17`, postfix `c01` | 421.99 | 381.6–439.3 |
  | Prefix `b17c01` and most zero bytes | 440.19 | 430.4–440.2 |
  | Prefix `b17c01` and leading zero digits | 426.52 | 421.1–435.0 |
  | Contains one digit | 417.82 | 413.1–421.3 |
  | Contains four digits | 399.93 | 282.6–424.3 |
  | Contains eight digits | 418.90 | 315.2–426.9 |
  | Contains 28 digits | 429.73 | 425.5–438.5 |

## Ranking and result transfers

- **Keep CPU tie-breaking for zero bytes.** Metal skips candidates below the current record’s zero-byte count. Each 32-thread SIMD group returns its highest qualifying count and a bit mask of all ties. The host ranks clustering and placement only for the highest counts in the batch.
- **Keep one zero prefilter per CPU block.** A single horizontal reduction skips a block when even the combined zero count falls short. Replacing one reduction per pair improved the five-salt kernel from 17.22 to 17.30 with one worker and 137.65 to 139.78 with ten. Kept it for eight salts.
- **Keep leading-zero minima for memory savings.** One atomic minimum offset per possible score cut the requested buffer from 1,048,580 to 164 bytes for a 2²²-salt dispatch. No speed gain. In five Metal trials of 2²⁹ salts, medians were 291.38 → 290.62 without a prefix, 287.26 → 286.63 with one digit and 291.82 → 291.03 with six. The unchanged most-zeros control measured 292.37 → 292.05. Fifteen single-dispatch trials were noisy (220.55 → 217.22 without a prefix).
- **Original mode costs.** CPU and Metal respectively reached 103.67 and 295.55 for most zeros, 113.09 and 292.69 for leading digits, 115.28 and 292.51 for prefix plus zero bytes, and 113.15 and 293.17 for prefix plus leading digits. Fixed prefix, postfix and both ends ranged from 113.72 to 115.66 on CPU and 293.82 to 297.04 on Metal. CPU trials covered 2²⁷ salts and Metal trials 402,653,184.

## CPU and GPU scheduling

- **Keep four 2²¹-salt commands and one worker per logical core.** The selected queue beat two 2²²-salt commands in four of five ten-worker trials. The median rose 3.2% with the same 8,388,608 salts in flight. Twelve workers and five commands gained another 0.7% but increased drain time in the earlier queue test. Five shuffled trials of 2³¹ salts per setting with the eight-salt CPU kernel and two rounds of wide shifts. Medians include a period of competing CPU load. Column headings give salts per command × commands in flight.

  | Workers | 2²² × 2 | 2²² × 3 | 2²¹ × 3 | 2²¹ × 4 | 2²¹ × 5 |
  | ---: | ---: | ---: | ---: | ---: | ---: |
  | 9 | 404.50 | 408.29 | 409.35 | 409.44 | 405.60 |
  | 10 | 400.89 | 409.81 | 410.52 | **413.62** | 412.88 |
  | 11 | 416.18 | 414.16 | 414.30 | 415.04 | 414.81 |
  | 12 | 412.53 | 415.80 | 414.76 | 415.19 | 416.43 |

- **Initial worker sweep.** Five trials of 2³¹ salts with two 2²²-salt commands and 128 threads per group. Worker counts 4, 6, 7, 8, 9, 10, 11 and 12 gave 346.40, 363.88, 369.26, 371.55, 373.42, 376.36, 389.95 and 385.29. Rates declined as the machine warmed.
- **Keep 128 threads per group.** Four combined trials per size from 64 to 512 in steps of 32, 1,610,612,736 salts each. The best median at 352 was 356.95 vs 354.97 at 128. Sizes 160 and 192 reached 356.67 and 355.37. This spread was below 1%. On Metal alone, 32 gave 279.44, 128 gave 292.11, 192 gave 296.74 and 384 gave 296.11. Requests above 512 were capped.

### Queue depth and stop latency

- **Avoid large batches with deep queues.** Each cell gives throughput in MH/s and median time past the requested stop in ms. Four shuffled combined runs of 1,610,612,736 salts per setting and seven separate time-limited runs. Ten workers, 128 threads per group, fair thermal state.

  | Salts per command | One in flight | Two in flight | Three in flight |
  | ---: | ---: | ---: | ---: |
  | 2¹⁸ | 245.92 / 3.96 | 283.84 / 3.99 | 322.76 / 4.32 |
  | 2¹⁹ | 268.57 / 4.34 | 303.25 / 4.08 | 335.39 / 4.02 |
  | 2²⁰ | 305.47 / 4.22 | 329.43 / 4.65 | 358.64 / 6.52 |
  | 2²¹ | 329.60 / 5.30 | 340.26 / 9.46 | 362.55 / 11.91 |
  | 2²² | 344.50 / 8.58 | 349.77 / 16.76 | 374.01 / 32.29 |
  | 2²³ | 358.27 / 14.28 | 356.93 / 34.70 | 353.10 / 38.25 |
  | 2²⁴ | 359.54 / 19.38 | 356.84 / 46.96 | 368.69 / 98.27 |

- **Smaller dispatches drain faster.** Five combined trials of 2³¹ salts with ten workers and the five-salt CPU kernel. Nine additional measurements of time past the requested stop. Same units as above.

  | Salts per command | Two in flight | Three in flight | Four in flight | Five in flight |
  | ---: | ---: | ---: | ---: | ---: |
  | 2²¹ | 365.62 / 9.94 | 382.64 / 14.70 | 383.64 / 15.39 | 385.70 / 26.30 |
  | 2²² | 376.00 / 21.01 | 381.73 / 27.09 | 384.77 / 32.32 | 384.37 / 31.08 |

- **Keep 25 ms polling.** Measured SIGINT to process exit 13 times per setting with two commands in flight. For 2²¹, 2²² and 2²³ salts per command, median latency fell from 44.33, 46.63 and 62.70 ms at 100 ms polling to 27.88, 26.02 and 48.09 ms.
- **Release trade-off.** Thirteen trials per build and stop method. The selected defaults cut median SIGINT-to-exit latency from 50.54 to 35.16 ms. Median time past a requested duration increased from 11.75 to 18.60 ms. The largest observed overrun decreased from 28.15 to 23.08 ms.

## Apple Silicon follow-up

The control is the release build of `df6c7d4` on the same M1 Pro. Compare shuffled trials within each workload. Check completed work, winning counter, address and score against the control before accepting a result.

### Final comparison

- **Keep the fixed-lane NEON probe and skip empty short-pattern pairs.** Five shuffled runs per binary and workload, 2²⁸ salts on CPU and 2³⁰ combined. All 100 runs matched the reference result and completed the full range. Values are medians in MH/s. Thermal state changed between workloads. CPU improvements were repeatable for targeted searches. Combined differences were small. The default most-zeros rate was effectively unchanged. These short trials do not replace the sustained comparison above.

  | Search | CPU before | CPU after | Change | Combined before | Combined after | Change |
  | --- | ---: | ---: | ---: | ---: | ---: | ---: |
  | Prefix `deadbeefcafebabe` | 142.04 | 147.60 | +3.9% | 434.37 | 438.74 | +1.0% |
  | Leading zero digits | 128.67 | 135.76 | +5.5% | 427.99 | 430.18 | +0.5% |
  | Contains `cafe` | 126.83 | 130.20 | +2.7% | 418.68 | 421.69 | +0.7% |
  | Prefix `b17`, postfix `c01` | 129.26 | 133.17 | +3.0% | 429.85 | 431.52 | +0.4% |
  | Most zero bytes | 133.54 | 133.39 | -0.1% | 440.19 | 440.36 | +0.0% |

### Metal

- **Keep three rounds and descending lanes.** Screened 54 shader configurations plus the release control, three shuffled trials of 2²⁷ salts each. All returned the control winner. Median MH/s below. The unmodified binary reached 326.02. Row schedules preserve inputs in separate destinations and [early parity](https://keccak.team/files/Keccak-implementation-3.2.pdf#page=17) includes iota. The first three early-parity variants below also fuse rho/pi and chi by row.

  | Schedule | One round | Two | Three | Four |
  | --- | ---: | ---: | ---: | ---: |
  | Control | 322.48 | 323.77 | 326.16 | 311.66 |
  | Early parity | 290.12 | 301.20 | 294.16 | 283.16 |
  | Early parity, reverse rows | 276.03 | 299.49 | 297.64 | 282.97 |
  | Early parity, separate planes | 285.30 | 313.30 | 304.55 | 307.74 |
  | Row-wise only | | 323.28 | 311.43 | |
  | Reverse rows only | | 323.55 | 314.73 | |
  | Column-wise theta | | 318.48 | 307.81 | |
  | Cyclic column order | | 313.03 | 304.70 | |
  | All deltas before columns | | 313.86 | 307.40 | |
  | Carry parity between rounds | | 313.59 | 293.52 | |
  | Rolling parity | | 313.22 | 294.31 | |
  | Balanced XOR tree | | 323.87 | 326.09 | |
  | SIMD ballot | | 321.67 | 326.70 | |

- **Keep one salt per thread.** With two/three rounds, sequential invocations processing 2, 4 or 8 salts reached 316.67/299.40, 310.98/292.51 and 311.93/286.58. Two concurrent states reached 68.20/87.11 with separate round bodies and 61.36/83.33 with alternating statements. Fixed aligned grids only.
- **Keep the automatic compiler limit.** With two/three rounds, limits of 384, 512, 576, 640 and 704 reached 323.68/325.44, 324.06/324.47, 313.75/306.94, 273.67/280.00 and 177.04/170.80. The ballot advantage over the three-round control was only 0.17% in this short screen.
- **Keep 128 threads per group.** With the three-round wide-shift shader and 2²⁸ salts, three shuffled trials gave 326.38 at 128. The best was 327.80 at 448 (+0.44%). Also screened 64, 96, 160, 192, 224, 256, 320, 352, 384 and 512. Medians ranged from 323.07 to 327.80.
- **Compilation.** The one-round control reported a 640-thread limit, versus 576 with row-wise early parity. Two and three rounds both reported 512, falling to 384 for two interleaved hashes. These are pipeline limits, not measured occupancy. The MSL compiler rejected `simd_vote::get_mask()` and a direct cast to `uint`. Conversion through `ulong` compiled.
- **Exclude 64-bit atomic ranking on M1.** [Apple's feature tables](https://developer.apple.com/metal/Metal-Feature-Set-Tables.pdf) list M1 as Apple7. Atomic ulong min/max requires Apple8 on macOS or Apple9+. For M1, screened a 32-bit key per 512 salts, with a biased 23-bit score and nine inverted offset bits. Biasing the score preserves qualifying zero-score matches.
- **Keep CPU tie-breaking.** Metal full ranks matched the CPU for all 2²⁰ zero-byte layouts. Both 32-bit variants matched the control on 1, 31, 33, 512, 513, 1,025, 65,536 and 4,194,304 salts with no prefix, `a` and `b17c01`. Five shuffled GPU trials of 2²⁹ salts without a prefix yielded 326.81 for the control, 320.43 with one atomic per qualifying SIMD group and 320.18 with individual atomics. Both save buffer capacity but cost about 2% throughput.

### CPU and scheduling

- **Keep the NEON fixed-lane probe.** Select the lane with the most constrained bits once per batch, including any mandatory leading zero digits. Reject all eight candidates together when none matches. Survivors still go through the complete check. Five shuffled 2²⁸-salt trials per search. The specialised variants also used the probe.

  | CPU workload | Control | Probe | Five specialised loops |
  | --- | ---: | ---: | ---: |
  | Prefix `deadbeefcafebabe` | 142.46 | 148.40 | 147.54 |
  | Prefix `b17`, postfix `c01` | 141.64 | 148.46 | 148.74 |
  | Leading zero digits | 138.18 | 147.65 | 147.61 |
  | Contains `cafe` | 136.59 | 135.49 | 140.50 |
  | Contains `deadbeef` | 143.36 | 143.23 | 143.75 |

- **CPU scheduling and setup.** Five shuffled trials per column for most zero bytes, 2²⁵ salts with one worker and 2²⁸ with ten. All experimental builds included the probe. Moving three independent EOR3 operations before the final two chi rows did not help. A four-block wrapper increased binary size and lost throughput. The preparation cache was thread-local, keyed by job and high counter.

  | Variant | One worker | Ten workers |
  | --- | ---: | ---: |
  | Control | 18.45 | 148.46 |
  | Probe | 18.45 | 148.55 |
  | Early EOR3 | 18.43 | 147.95 |
  | Critical path, vector only | 18.47 | 148.97 |
  | Critical path, both streams | 18.48 | 149.81 |
  | Latency scheduling | 18.47 | 148.60 |
  | Specialised loops | 18.46 | 148.78 |
  | Four blocks per call | 18.34 | 143.30 |
  | Prepared state cache | 18.42 | 148.31 |

- **Prefer skipping empty short-pattern pairs.** Compressing byte masks with SHRN gave 136.28 for `cafe` versus 136.59 for the original. A second screen (five trials of 2²⁸) reached 137.46 for both the control and probe, 140.83 skipping pairs with no matches before unpacking, 140.99 with a dedicated short loop and 142.15 with five specialised loops. The small extra gain did not justify separate implementations.
- **Keep the current build profile and instruction order.** Trained LLVM PGO on 2²⁴ CPU salts each for most zeros, leading zeros, prefix and short/long inclusion. Five trials of 2²⁸ gave 149.16 vs 147.88 for the untrained probe on most zeros and 138.30 vs 137.46 for short inclusion. In five shuffled combined trials of 2³⁰ salts the original reached 444.44, probe 443.35, PGO 445.46 and critical-path scheduling of both streams 440.11. The small CPU gains did not translate into convincing combined improvements.
- **Keep inherited QoS and CPU batches of 2¹⁶.** In that combined sweep the configurable control gave 446.23. User-initiated Metal submission reached 447.12, utility CPU workers 388.07 and both priority changes 386.27. With default priorities, CPU batch exponents 12/14/15/17/18 gave 445.84/445.98/444.94/444.26/446.59. Temperature rose during the sweep and differences below 1% are inconclusive.

## Pending experiments

Move each result to its component above. Record the configuration, control, measurement and decision, including failed or inconclusive attempts. Repeat a discarded approach only if the hardware, toolchain, workload or implementation changes enough to warrant it.

- [ ] **CPU batch size.** Combined throughput screened above. Remaining comparisons are CPU-only throughput and stop latency across batch sizes.
- [ ] **Ranking table setup.** The dashboard sorts up to 2²⁰ zero-byte layouts before mining. Compare merging identical partial ranks after each byte. Measure startup separately from throughput.

## Measurement conditions

- **Machine** — Apple M1 Pro with 10 CPU cores and 16 GPU cores, Rust 1.96.0, native arm64 release on AC power, 2026-12-18. Control code at `ef37674`.
- **Workload** — Foundry's proxy, init code `0x00`, zero salt prefix and counter 0 unless specified. For fixed ranges, match the winning salt, address and score before comparing rates.
- **Method** — Unless specified, use medians of three shuffled trials over identical ranges within one sweep. Pipeline compilation is excluded and queue drain is included. Save the control binary before editing.
- **Fixed-range example** — Build with `cargo build --release --locked` and run `target/release/halite --benchmark --backend both --attempts 2147483648 --json`. The expected winning counter is 124,428,737 with score 1,573,921.
