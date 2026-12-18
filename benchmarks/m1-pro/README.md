# M1 Pro CREATE2 runs

[Short trial results](PROGRESS.md) are calculated from saved logs. Run `python3 benchmarks/m1-pro/report.py` from the repository root to regenerate the tables without starting any miners.

## Short trials

Each configuration uses three 60-second trials. The runner skips logs containing `VALID END`. It archives incomplete logs as `.partial*` and repeats those trials from a fresh warmup. Every checkpoint is flushed to disk. Files numbered 1–3 contain short rounds. The logs include UTC timestamps and commands. Local paths are relative to the fixture directory. Three Vanity CPU launch attempts failed before mining because of an interactive prompt. The patch supplies the selection, prefix and confirmation for the sole Bench artifact. The failed logs are retained as `.invalid*`.

## Environment and sources

Apple M1 Pro, 8 performance and 2 efficiency cores, 16 GPU cores, 16 GB RAM. macOS 27.2.1 (26B131), AC low power mode off. Rust 1.96.0 (ac68faa20), Xcode 27.3 (27C47), Forge 1.10.1 (7c15a1dd0c), Solidity 0.8.37. All four executables are native arm64. Each source copy started from the following snapshot with its corresponding lockfile. The local Halite and Vanity working tree edits were excluded.

| Source | Revision | CPU accounting | GPU batch |
| --- | --- | --- | ---: |
| [Halite](https://github.com/reednaa/halite) | b17682fea48cfcc7dbc0b30d1471876805245109 | ARM SHA-3, 65,536 | 2,097,152 |
| [Saltmill](https://github.com/ccashwell/saltmill) | 0.3.0 crate, f55d57205b5cbf6006aca28eb08667cecfa60392 | SHA-3 NEON, 4,096 | 67,108,864 |
| [Vanity](https://github.com/alexroan/vanity) | 847b47310dae932d10cfefefce193cbfc72ba4c8 | Rayon, 262,144 | 262,144 |
| [1miner](https://github.com/1inch/1miner) | cd6b6df5c038e5abf85f075a78c2ae21a44952a2 | 4,096 plus round remainder | 16,777,216 |

Halite was rebuilt from a clean archive of `b17682f` with the saved timing patch and `cargo build --release --locked --offline`. The instrumented arm64 binary had SHA-256 `5c1b9a9a6d6400623596623795bfbb766f3c5d1ffd4640e185bd33e87f8d3afb`. All Halite correctness checks and measurements were repeated. Earlier Halite trials were excluded. Other miners retained their completed trials, so the replacement CPU and Metal measurements were grouped instead of fully interleaved. Check UTC timestamps in the logs for the actual order.

Use the four named source directories under target/compare. Apply each corresponding patch with `patch -p1` inside its source directory. Copy the saved .lock as Cargo.lock. Copy thermal.swift and build.sh into target/compare, then run `bash build.sh` there. Builds use `cargo build --release --locked` with default features, adding `--features metal` for 1miner. Place the saved foundry.toml and src/Bench.sol in a clean fixture directory there. Run `forge build`, `forge inspect src/Bench.sol:Bench bytecode` and `cast keccak "$code"` in fixture and compare against the saved code and hash. Run `python3 ../../benchmarks/m1-pro/run.py check` from target/compare and confirm all 11 checks pass before timing.

Every CPU search uses ten workers, including combined mode. Halite and Vanity start with a zero prefix and counter. Saltmill uses seed zero with separate CPU and GPU tags and worker or dispatch counters. 1miner uses randomized salts with device, work item and round coordinates. The check logs retain the first part of the output and an independently verified match per configuration.

## Measurements

The runner waits ten idle seconds and checks for nominal thermal state before each trial. Thermal codes 0–3 mean nominal, fair, serious and critical. AC and thermal state are sampled at each checkpoint. Other applications were left open. Background activity may affect these results.

The instrumentation adds a shared counter and monotonic clock at batch completion. It can add synchronization overhead. POINT fields give the target, elapsed nanoseconds and cumulative salts. POINT 0 starts warmup at the first completion. In Saltmill hybrid mode it waits for GPU work. POINT 10 ends warmup and establishes the count baseline. All later times are relative to that baseline. Rates use actual elapsed times at the first completed batch on or after each target. Combined rates count both devices on one clock. The 30-second reading uses points 20–30. The minute average uses points 10–60 with elapsed time reset at point 10. The runner exits the instrumented miner at the last checkpoint, excluding outstanding work.
