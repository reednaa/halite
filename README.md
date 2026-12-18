# Halite

High-performance CREATE2 salt mining for Apple Silicon.

Halite runs locally on macOS. On Apple Silicon the default search runs ARM CPU workers and a Metal compute shader concurrently. It prints a checksummed address, a 32-byte salt and a command to verify the result with Foundry. It never signs, broadcasts or deploys anything.

## Install

For a source build, use native arm64 Rust 1.96 or newer on Apple Silicon.
Metal shaders compile at runtime. Foundry is optional.

Once the first release is published, choose either installation method.

```sh
cargo install halite --locked
# Or install the prebuilt Apple Silicon binary
brew install reednaa/tap/halite
```

Try `halite --help` or `halite --benchmark --backend both --seconds 30`.

## Use the Rust library

After publication, run `cargo add halite --no-default-features` to skip the
CLI dependencies. The CPU backend remains available without Metal.

```rust
use halite::{Deployment, FOUNDRY, Miner, checksum, keccak256};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let deployment = Deployment {
        deployer: FOUNDRY,
        init_code_hash: keccak256(&[0x60, 0, 0x60, 0, 0xf3]),
    };
    let result = Miner::new(deployment).prefix("cafe")?.search()?;
    assert_eq!(deployment.address(&result.salt), result.address);
    println!("{}", checksum(&result.address));
    Ok(())
}
```

The prefix helper starts at zero with a zero-filled 24-byte salt prefix.
It blocks until a match or counter exhaustion. Use `halite::engine::Miner`
for attempt limits, timeouts, custom salt prefixes and progress callbacks.

## Build from source

From the repository root, build Halite and add it to your current shell's `PATH`.

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
halite --help
halite --benchmark --backend both --seconds 30
```

The benchmark uses one byte of demo init code (`0x00`), a zero salt prefix and counter 0 unless overridden. It searches real salts and keeps going after a match. The default duration is 15 seconds if you give no limit. Timing excludes pipeline compilation and includes finishing submitted batches.

Try a reproducible search with sample bytecode.

```sh
halite --init-code 0x60006000f3 --start 0 --prefix cafe
```

The first match is `0xcAFEf4a6c673e5420e4232f5F31BbB5EC897EA54` at counter 8085. The salt is that number in big-endian bytes, padded to 32 bytes. These commands independently compute the same result.

```sh
salt=0x0000000000000000000000000000000000000000000000000000000000001f95
halite --init-code 0x60006000f3 --salt "$salt" --prefix cafe
cast create2 --init-code 0x60006000f3 --salt "$salt"
```

## Use your Foundry project

Run these commands from your Foundry project. The default deployer is Foundry's deterministic deployment proxy, `0x4e59b44847b379578588920ca78fbf26c0b4956c`. Override it with `--deployer 0x...` if a different contract will execute CREATE2. The EOA sending the transaction can be a separate address.

Start with the **exact creation bytecode plus ABI-encoded constructor arguments** for the intended build. A different compiler configuration, library address, metadata setting or constructor value can change the result. Use the creation bytecode field `bytecode`. The already-deployed runtime code is a different input.

For a contract without constructor arguments, substitute your own contract identifier.

```sh
code=$(forge inspect src/MyContract.sol:MyContract bytecode)
halite --init-code "$code" --prefix cafe --postfix 00
```

For a constructor taking an address and a uint256, append the ABI encoding without a selector. Replace the example values with the actual constructor arguments.

```sh
args=$(cast abi-encode 'f(address,uint256)' 0x1111111111111111111111111111111111111111 42)
init="${code}${args#0x}"
hash=$(cast keccak "$init")
halite --init-code-hash "$hash" --most-zeros --checkpoint run.json --output records.jsonl
```

You can also use `--init-code-file init.hex` for a file containing the hex string, or `--init-code-file -` for stdin. Supply exactly one of the three input options. A hash is the 32-byte Ethereum Keccak-256 digest of the complete init code.

Use the full salt from the result with the same deployer and exact init code. The result summary includes a `cast create2` command for a local cross-check. Address derivation alone does not check on-chain availability or simulate constructor execution.

See [EIP-1014](https://eips.ethereum.org/EIPS/eip-1014), [Foundry deterministic deployments](https://www.getfoundry.sh/guides/deterministic-deployments-using-create2/) and [cast create2](https://www.getfoundry.sh/reference/cast/create2).

## Search modes

Patterns accept 1–40 hex digits, optional `0x`, any letter case, and odd lengths. Inclusion checks every starting digit, including the second half of a byte. Use one row from the table with an init code or hash.

| Goal | Options |
| --- | --- |
| Starts with cafe | `--prefix cafe` |
| Ends with bad | `--postfix bad` or `--suffix bad` |
| Both ends | `--prefix 000 --postfix 777` |
| Anywhere | `--contains deadbeef` or `-m deadbeef` |
| Starts with dead, skips four digits, then beef | `--pattern 'dead????beef'` |
| Either prefix with a shared ending | `--prefix cafe --prefix feed --postfix 00` |
| Either fixed pattern | `--pattern 'c?fe' --pattern 'b??f'` |
| Best zero-byte rank, the default | `--most-zeros` |
| Best zero-byte rank among addresses starting with b17c01 | `--prefix b17c01 --most-zeros` |
| Longest zero run immediately after b17c01 | `--prefix b17c01 --most-leading-zeros` |
| Longest zero run at the start of the address | `--most-leading-zeros` |
| Stop at six or more zero bytes | `--stop-zeros 6` |

Pattern searches stop on a match. In-flight batches finish so an earlier matching salt can still win. Ranking continues until stopped or a limit is reached. Use `--seconds 60` for active mining time or `--attempts 100000000` for an upper bound on the number of salts.

### Fixed patterns and alternatives

**Migration** — Earlier versions accepted `--pattern` as an alias for `--contains`. Use `--contains` for substring searches. Existing checkpoints retain their original meaning.

`--pattern` starts at the first address digit. Each `?` skips one digit. Omitted trailing digits are unrestricted. Quote patterns so your shell leaves the question marks intact.

Repeat either `--prefix` or `--pattern` up to eight times. Each salt is hashed once and any alternative can win. The dashboard accounts for overlaps when computing the probability of a match. Ranking accepts one optional literal prefix. Substring searches run separately.

A postfix and a bitmask can apply to all alternatives. The miner rejects conflicting constraints. For arbitrary bits, supply two 20-byte hex strings for `address & mask == value`. For example, this search requires the high bit of the first byte and a zero low bit in the last byte.

```sh
halite --init-code 00 \
  --mask  0x8000000000000000000000000000000000000001 \
  --value 0x8000000000000000000000000000000000000000
```

In Rust, combine constraints with `AddressMask::and` and pass alternatives to `Goal::any`.

### Ranking prefix matches

Both ranking modes keep searching after the first prefix match. Use `--output records.jsonl` to save improvements and `--checkpoint run.json` to resume later. A lower salt counter wins equal scores.

- `--most-zeros` ranks whole `00` bytes across the entire address, including the prefix. A longer run after the prefix only appears if it wins the byte ranking. You can add `--stop-zeros N` to stop at a byte target.
- `--most-leading-zeros` counts consecutive zero hex digits starting immediately after the prefix. For example, `0xabc000f…` scores 3 with `--prefix abc`. Without a prefix, counting starts at the first address digit.

Ranked JSON results include `zero_run_digits` in both modes. The `score` field holds the active ranking score. The existing `leading_zeros` field counts whole zero bytes from the address start.

### How long should a search take?

Estimated **mean** search times at 350 million salts/s assume independent, uniformly distributed addresses. There is still about a 37% chance of no match after one mean search time. These estimates exclude startup and batch completion.

| Goal | Expected salts | Mean time |
| --- | ---: | ---: |
| `--prefix cafe --postfix beef` | 4.29 billion | 12 seconds |
| `--prefix 0000000000` | 1.10 trillion | 52 minutes |
| `--stop-zeros 6` anywhere | 7.61 billion | 22 seconds |
| `--stop-zeros 7` anywhere | 972 billion | 46 minutes |
| `--stop-zeros 8` anywhere | 153 trillion | 5 days |

For fixed ends the expected work is 16 raised to the number of distinct constrained digits. With no prefix, each byte has probability 1/256 of being zero. The dashboard accounts for the required prefix, including an odd final digit, when estimating the chance of reaching a threshold or beating the current record. It also accounts for overlaps in inclusion searches.

### How the score works

An EVM address is **20 bytes** (40 hex digits). The salt and init-code hash are each 32 bytes. Count only complete, aligned `00` address bytes. Neither `0a` nor `a0` counts. Compare these fields in priority order.

1. Total number of zero bytes.
2. Connected pairs. Each maximal run of length *r* contributes *r* × (*r* − 1) / 2. Four connected zeros give six pairs, two separate runs of two give two pairs.
3. Number of zero bytes in runs touching either end, counting each byte once.
4. Number of leading zero bytes.

A lower counter wins a complete tie. The integer score is `(total << 18) | (pairs << 10) | (ends << 5) | leading`. A single extra zero wins over any combination of tie-breakers.

With each `0` denoting a whole zero byte and each `x` a nonzero byte, the test suite checks this order from best to worst.

```text
000000 > 0000xx > 00xx00 > 0x0x00 > 000xxx > xxx000 > 0xx0x0 > 00xxxx > 0xxxxx > xx0xxx
```

Metal counts zero bytes and skips candidates below the incumbent's total. Each 32-thread group sends its best qualifying count and a bit mask of **all ties**. The CPU recomputes the highest-count candidates in each batch and ranks them. A candidate tying the current zero count can still win on clustering or placement. Every new record is checked independently with a full Keccak-256 implementation.

## Controls and saved results

The interactive dashboard opens when stdin, stdout and stderr are terminals. It shows live CPU and GPU throughput, elapsed time, total salts, thermal state, the current record, recent improvements and odds. Rates in MH/s are millions of salts per second.

At 80×24 or larger, the dashboard plots the exponential approximation to the wait for a hit. The marker tracks salts searched in units of expected work. After five means it stays at the right edge. The percentage shows how many equivalent runs would have hit by now. Each new salt still has the same chance of success. P50, P90 and P99 are total search times at the current smoothed rate. The mean also estimates the remaining wait at that rate.

Run `halite --mock` to preview the interactive dashboard with a looping 30-second synthetic session. It starts ten seconds in with populated charts. Mock mode skips miner setup, disables copying and writes no results. The example addresses and salts are unrelated.

The three Braille sparklines track combined, CPU and GPU throughput on independent scales. A new record flashes mint for 400 ms, or gold when the zero-byte count increases. Highlighted digits stay mint.

The curve uses Braille dots by default (`--curve-style braille`). Pass `--curve-style blended` for a solid fill with a shaded edge in true-color terminals. Setting `NO_COLOR` switches the curve back to Braille.

For ranked searches the curve tracks a strictly better score and restarts after the batch that improved the record. A fixed `--stop-zeros` target stays in place across improvements. Milestones show the mean wait and the chance of reaching each threshold over all salts tried this session. ◆ marks the current best. “Beats” compares the record with runs of the same session size, excluding ties. Resuming keeps the saved record and starts fresh work counters.

| Key | Action |
| --- | --- |
| Space or P | Pause or resume |
| c | Toggle the gold cumulative probability line (0–100%) over the waiting-time curve |
| r | Switch between odds and the last 32 ranked records plotted by session time and logarithmic rarity |
| s | Copy best salt on macOS |
| a | Copy best address on macOS |
| q, Esc or Ctrl-C | Finish submitted work and print a summary |

Use `--no-tui` for text progress or `--json` for one final JSON object on stdout. In JSON, `best` is null if no match was found. Read `best.salt` as a hex string to preserve all 32 bytes. Add `--output records.jsonl` to append each verified improvement. The log and checkpoint must be different files.

```sh
halite --init-code 0x00 --most-zeros --seconds 60 --checkpoint demo.json --output demo.jsonl
halite --resume demo.json --seconds 60 --output demo.jsonl
```

Use a fresh filename for `--checkpoint`. The checkpoint saves the deployment, salt prefix, search mode, next safe counter and best result. It is updated on improvements, roughly every 10 seconds, and at clean exit. A crash may repeat a little work. Resumption keeps the best zero rank and continues searching for further matches in pattern mode. Pass new time, attempt, stop and output options when resuming.

The miner searches a 24-byte prefix followed by an unsigned big-endian 64-bit counter. Ordinary runs randomize the prefix. Set `--start 0` for reproducibility or `--start 0x10000` to begin at another counter. An explicit start uses a zero prefix unless `--salt-prefix` is supplied. The latter accepts 0–24 bytes and pads on the right with zeros. The two backends share one allocator and receive distinct ranges.

## Performance and testing

See the [optimisation log](OPTIMISATIONS.md) for measured changes, rejected experiments and pending tests.

```sh
halite --benchmark --backend cpu --seconds 30 --no-tui
halite --benchmark --backend gpu --seconds 30 --no-tui
halite --benchmark --backend both --seconds 30 --no-tui
halite --benchmark --backend both --seconds 720 --no-tui
halite --benchmark --backend both --contains deadbeef --seconds 20 --no-tui
```

`--backend auto` uses both devices when Metal is available and explains any CPU fallback. `--backend both` and `--backend gpu` require Metal. GPU mode still uses the host to submit work, rank ties and verify records.

In auto and combined searches, CPU workers can begin while Metal compiles. Auto mode can finish before Metal is ready. Explicit `both` waits for successful initialization even if CPU workers already found a match. GPU-only runs and timed benchmarks wait for setup before starting the search clock.

Before joining a search, the compiled Metal pipeline returns 32 sample addresses and its selected result for comparison with independent CPU calculations. This check runs outside the allocated search ranges and contributes no attempts. A failure disables Metal in auto mode and fails a required Metal run.

By default Halite uses all logical CPU cores and submits up to four Metal commands at a time. Each command searches up to 2,097,152 salts. Set `--threads 6` to leave more CPU capacity for other tasks. Try `--gpu-batch 1048576` for quicker stops. Smaller batches can reduce throughput. Compare settings on the same machine after it has warmed up.

On Apple Silicon each CPU worker hashes eight salts per loop. It interleaves three pairs of NEON states using ARM SHA-3 instructions with two independent hashes in integer registers. Metal splits each 64-bit lane into even and odd bit planes. It rotates each plane by shifting a 64-bit word containing two copies of that plane. Both backends precompute the constant part of the first round and calculate only the required output lanes in the last round.

### Benchmarked on Apple M1 Pro

#### CREATE2 prefix search

Each miner searched for the same CREATE2 prefix `deadbeefcafebabe` on an Apple M1 Pro (10 CPU cores, 16 GPU cores). Rates are medians of three trials in **MH/s** after a 10-second warmup. The 30 s reading covers seconds 20–30. The 60 s reading averages the entire trial.

| Miner | CPU 30 s | CPU 60 s | Metal 30 s | Metal 60 s | CPU + Metal 30 s | CPU + Metal 60 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Halite | 147.50 | 147.51 | 319.89 | 319.99 | 435.51 | 435.88 |
| Saltmill | 103.23 | 103.03 | 246.74 | 247.40 | 344.88 | 344.44 |
| Vanity | 30.65 | 30.41 | 139.28 | 140.57 | — | — |
| 1miner | 89.24 | 88.09 | 196.90 | 197.57 | — | — |

Vanity and 1miner run CPU and GPU searches separately. On OpenCL, 1miner reached 199.39 MH/s at 30 s and averaged 199.48 MH/s over 60 s.

Adding ten CPU workers changed the 60-second Metal median by +36.2% for Halite and +39.2% for Saltmill.

See [benchmark inputs, revisions and individual trials](BENCHMARKS.md).

#### Earlier Halite measurements with the default benchmark input

| Configuration | Specification |
| --- | --- |
| Processor | Apple M1 Pro |
| CPU | 10 cores |
| GPU | 16 cores |
| Toolchain | Rust 1.96.0 |
| Build | Native arm64, release |
| CPU workers | 10 when CPU mining is enabled |
| Metal batch size | 2,097,152 salts |
| Commands in flight | Up to 4 |
| Power source | AC |

Halite averaged **412.91 million salts/s over 12 minutes**, up 15.2% from 358.48 million/s for the original build at `ef37674`. The two releases ran back to back on AC power with their respective defaults, original first. Both used the default benchmark input and found the same winning salt. Foundry verified the address.

| 12-minute run | Salts searched | CPU MH/s | Metal MH/s | Combined MH/s |
| --- | ---: | ---: | ---: | ---: |
| Original | 258,109,276,160 | 90.61 | 267.87 | 358.48 |
| Optimised | 297,303,736,320 | 101.89 | 311.02 | **412.91** |

The optimised build averaged about 414.04 MH/s in the first four minutes and 410.78 MH/s in the last four. macOS reported a fair thermal state throughout both runs.

The shorter measurements use the same input. The most-zeros rows report medians of three 30-second runs per backend in shuffled order. The inclusion row reports one 20-second run.

| Search | Backend | Duration | Million salts/s |
| --- | --- | ---: | ---: |
| Most zeros | CPU | 30 s | 138.93 |
| Most zeros | Metal | 30 s | 325.08 |
| Most zeros | Both | 30 s | **423.07** |
| Contains deadbeef | Both | 20 s | 419.39 |

The CPU and GPU share power and cooling capacity. Their standalone rates do not add up to combined throughput. Temperature, power and background load affect the results.

### Verification

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --release --locked --all-targets
# Run these additional tests in a macOS session with a visible Metal GPU.
cargo test --locked --test backends -- --ignored --test-threads=1
```
