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

- **Keep CPU tie-breaking for zero bytes.** Each GPU SIMD group returns its highest qualifying count and a bit mask of all ties. The host ranks clustering and placement only for the highest counts in the batch.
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

## Pending experiments

Move each result to its component above. Record the configuration, control, measurement and decision, including failed or inconclusive attempts. Repeat a discarded approach only if the hardware, toolchain, workload or implementation changes enough to warrant it.

- [ ] **Metal scheduling with wide shifts.** The one-round variant now reports a 640-thread pipeline limit, up from 576 with native rotates. Recheck compiler limits and group sizes for one to three rounds. Try row-wise rho and chi, column-wise theta and carrying column parities between rounds.
- [ ] **Multiple salts per Metal thread.** Compare two, four or eight sequential hashes and two interleaved hashes per invocation. Keep ranges and output capacity identical. Check register pressure.
- [ ] **Compact full ranks on Metal.** Prototyped a 32-bit maximum per 512 salts (23 score bits and nine offset bits) and one 64-bit maximum per dispatch. The host compiled. GPU support, exact ranking and throughput remain untested. Include initial dispatch cost and prefixes that permit zero-score matches.
- [ ] **CPU block rejection for fixed patterns.** Probe the most constrained lane of a prefix, postfix or both ends across eight addresses before unpacking. For leading zeros compare the first lane with the minimum run.
- [ ] **CPU batch size.** Compare 2¹² through 2¹⁸ salts per batch on CPU alone and with Metal. Measure the cost of more frequent locking alongside stop latency.
- [ ] **Worker scheduling priority.** Compare inherited macOS priority with a user-initiated Metal submission thread and utility-priority CPU workers, separately and together.
- [ ] **Ranking table setup.** The dashboard sorts up to 2²⁰ zero-byte layouts before mining. Compare merging identical partial ranks after each byte. Measure startup separately from throughput.

## Measurement conditions

- **Machine** — Apple M1 Pro with 10 CPU cores and 16 GPU cores, Rust 1.96.0, native arm64 release on AC power, 2026-12-18. Control code at `ef37674`.
- **Workload** — Foundry's proxy, init code `0x00`, zero salt prefix and counter 0 unless specified. For fixed ranges, match the winning salt, address and score before comparing rates.
- **Method** — Unless specified, use medians of three shuffled trials over identical ranges within one sweep. Pipeline compilation is excluded and queue drain is included. Save the control binary before editing.
- **Fixed-range example** — Build with `cargo build --release --locked` and run `target/release/halite --benchmark --backend both --attempts 2147483648 --json`. The expected winning counter is 124,428,737 with score 1,573,921.
