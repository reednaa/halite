# CREATE2 benchmarks on Apple Silicon

Each miner searched for the same CREATE2 prefix `deadbeefcafebabe` on an Apple M1 Pro (10 CPU cores, 16 GPU cores). Rates are medians of three trials in **MH/s** after a 10-second warmup. The 30 s reading covers seconds 20–30. The 60 s reading averages the entire trial.

| Miner | CPU 30 s | CPU 60 s | Metal 30 s | Metal 60 s | CPU + Metal 30 s | CPU + Metal 60 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Halite | 147.50 | 147.51 | 319.89 | 319.99 | 435.51 | 435.88 |
| Saltmill | 103.23 | 103.03 | 246.74 | 247.40 | 344.88 | 344.44 |
| Vanity | 30.65 | 30.41 | 139.28 | 140.57 | — | — |
| 1miner | 89.24 | 88.09 | 196.90 | 197.57 | — | — |

Vanity and 1miner run CPU and GPU searches separately. On OpenCL, 1miner reached 199.39 MH/s at 30 s and averaged 199.48 MH/s over 60 s.

Adding ten CPU workers changed the 60-second Metal median by +36.2% for Halite and +39.2% for Saltmill.

[Individual trials and ranges](#results) · [Run details and raw logs](benchmarks/m1-pro/README.md)

## Software and configurations

| Miner | CPU only | GPU only | CPU + GPU |
| --- | --- | --- | --- |
| [Halite](README.md) | ARM SHA-3 / NEON | Metal | Concurrent |
| [Saltmill](https://docs.rs/crate/saltmill/latest) | ARM SHA-3 / NEON | Metal | Concurrent |
| [Vanity](https://github.com/alexroan/vanity) | Rayon | Metal via wgpu | Unsupported |
| [1miner](https://github.com/1inch/1miner) | CPU | Metal | Separate backends |

Use one miner at a time. In GPU-only runs the host may dispatch work and verify results. Disable CPU salt searching. Confirm the actual backend from logs and reject silent fallbacks. Test 1miner's OpenCL backend separately if available.

Before timing, pin each repository to a clean commit and record its URL, revision, build command, features and lockfile. Use native arm64 release builds, a shared stable Rust toolchain where supported and each project's default kernel and batch settings. Enable Metal explicitly where required. Use all logical cores for CPU mining where configurable. Record actual worker counts, batch sizes and any overrides.

## Shared workload

Use plain CREATE2 with a case-insensitive address prefix. Exclude CREATE3, factory-specific salt transformations, zero ranking and checksum constraints.

| Input | Value |
| --- | --- |
| Deployer | `0x4e59b44847b379578588920ca78fbf26c0b4956c` |
| Foundry fixture | `pragma solidity ^0.8.20; contract Bench {}` in `src/Bench.sol` |
| Correctness prefix | `cafe` |
| Timed prefix | `deadbeefcafebabe` (16 hex digits, 64 bits) |

1. Build the fixture once in a clean Foundry project. Save the artifact, compiler version and build settings. Extract the creation bytecode with `forge inspect src/Bench.sol:Bench bytecode` and hash it with `cast keccak "$code"`.
2. Select that artifact in Vanity. Supply the same creation bytecode or its Keccak-256 hash to the other miners. Check every miner's effective deployer and init-code hash against the saved values.
3. For each configuration, find a short-prefix match and verify the full salt and address independently with `cast create2 --deployer "$deployer" --init-code "$code" --salt "$salt"`. Require the recomputed address to match the reported address and begin with `0xcafe`.
4. Switch to the timed prefix. A match is extremely unlikely during a trial. If a match stops a run early, verify it, log the interruption and repeat with a fresh salt range. Use the same starting counter and salt prefix where supported. Record any randomized or miner-specific salt layouts.

## Measurement procedure

- **Host.** Use the same Apple M1 Pro (10 CPU cores, 16 GPU cores) on AC power throughout. Record RAM, macOS, power mode, Rust, Xcode, Foundry and Solidity versions. Close unrelated workloads and pause builds. Start each trial at nominal thermal state after a consistent idle interval.
- **Timing.** Finish compilation, artifact selection and pipeline initialization before timing. Warm up the active search for 10 seconds in the same process. Sample cumulative completed salts and a monotonic clock at the first completed batch boundary after warmup and again after at least 60 seconds. Include dispatch, synchronization and normal verification overhead. Count only completed work.
- **Repetitions.** Run three rounds per backend group. Rotate miner order each round and save the order. Keep all valid trials, including slow ones. Document invalid trials and repeat them.
- **Checkpoint.** Measure the 30-second rate over seconds 20–30 after warmup.
- **Metric.** Compute MH/s as `(end_count - start_count) / elapsed_seconds / 1,000,000`. Report the median and range of the three short trials. Compute combined throughput from completed salts over shared wall time. Compare combined and GPU-only medians within each miner.

### Timing compatibility

Inspect the pinned versions before running. Confirm each CLI accepts the shared workload and exposes completed counts. Use minimal logging instrumentation if needed, save the patch and disclose it with the results. If equivalent timing or inputs cannot be established, list the configuration separately with the reason.

Vanity's [built-in benchmark](https://github.com/alexroan/vanity#readme) uses a fixed 2²²-candidate range. [1miner's benchmark scripts](https://github.com/1inch/1miner#readme) use their own timing windows. Halite defaults to zero-byte ranking. Use the shared prefix search for all timed runs. Keep any built-in benchmark numbers separate.

## Results

Rates are in MH/s. The 30-second column shows the median rate over seconds 20–30 after warmup. Each trial column averages the full 60 seconds.

| Miner | Backend | 30 s | Trial 1 | Trial 2 | Trial 3 | 60 s median [min–max] |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Halite | CPU | 147.50 | 147.63 | 147.51 | 140.04 | 147.51 [140.04–147.63] |
| Saltmill | CPU | 103.23 | 105.28 | 101.49 | 103.03 | 103.03 [101.49–105.28] |
| Vanity | CPU | 30.65 | 30.66 | 30.12 | 30.41 | 30.41 [30.12–30.66] |
| 1miner | CPU | 89.24 | 88.47 | 88.09 | 87.67 | 88.09 [87.67–88.47] |
| Halite | Metal | 319.89 | 319.99 | 320.09 | 319.04 | 319.99 [319.04–320.09] |
| Saltmill | Metal | 246.74 | 247.40 | 243.95 | 248.87 | 247.40 [243.95–248.87] |
| Vanity | Metal | 139.28 | 142.64 | 137.02 | 140.57 | 140.57 [137.02–142.64] |
| 1miner | Metal | 196.90 | 197.57 | 196.95 | 198.14 | 197.57 [196.95–198.14] |
| Halite | CPU + Metal | 435.51 | 435.88 | 436.25 | 430.12 | 435.88 [430.12–436.25] |
| Saltmill | CPU + Metal | 344.88 | 336.60 | 344.55 | 344.44 | 344.44 [336.60–344.55] |
| 1miner | OpenCL | 199.39 | 199.59 | 199.40 | 199.48 | 199.48 [199.40–199.59] |
