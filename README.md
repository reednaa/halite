# Halite

High-performance CREATE2 and CREATE3 salt mining for Apple Silicon, with [CreateX and custom factory support](#create3-and-factory-salts).

Halite runs locally on macOS. On Apple Silicon the default search runs ARM CPU workers and a Metal compute shader concurrently. It prints a checksummed address, a 32-byte salt and a command to verify the result with Foundry. It never signs, broadcasts or deploys anything.

![Halite mining on an Apple M1 Pro, showing CPU and GPU throughput, cumulative probability and record progression](docs/halite-demo.gif)

## Install

On Apple Silicon, install the prebuilt binary with Homebrew.

```sh
brew install reednaa/tap/halite
```

You can also download the binary from [GitHub Releases](https://github.com/reednaa/halite/releases)
or build from source with native arm64 Rust 1.96 or newer. Metal shaders compile
at runtime. Foundry is optional.

```sh
cargo install halite --locked
```

Try `halite --help` or `halite --benchmark --backend both --seconds 30`.

## Use the Rust library

Run `cargo add halite --no-default-features` to skip the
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

For a custom factory, pass a `Factory` to the same prefix helper. Use `factory.job(prefix)?` for bounded searches with `halite::engine::Miner`.

```rust
use halite::{CREATEX, Factory, SaltDerivation};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let factory = Factory::create3(CREATEX).with_derivation(SaltDerivation::CreateX {
        caller: Some([0x11; 20]),
        chain_id: None,
    });
    let prefix = factory.derivation.salt_prefix();
    let job = factory.job(prefix)?;
    let raw_salt = job.salt(42);
    assert_eq!(job.factory().address(&raw_salt)?, job.address(42));
    Ok(())
}
```

## Benchmarked on Apple M1 Pro

### CREATE2 prefix search

Each miner searched for the same CREATE2 prefix `deadbeefcafebabe` on an Apple M1 Pro (10 CPU cores, 16 GPU cores). Rates are medians of three trials in **MH/s** after a 10-second warmup. The 30 s reading covers seconds 20–30. The 60 s reading averages the entire trial.

| Miner | CPU 30 s | CPU 60 s | Metal 30 s | Metal 60 s | CPU + Metal 30 s | CPU + Metal 60 s |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Halite | 147.50 | 147.51 | 319.89 | 319.99 | 435.51 | 435.88 |
| Saltmill | 103.23 | 103.03 | 246.74 | 247.40 | 344.88 | 344.44 |
| Vanity | 30.65 | 30.41 | 139.28 | 140.57 | — | — |
| 1miner | 89.24 | 88.09 | 196.90 | 197.57 | — | — |

Vanity and 1miner run CPU and GPU searches separately. On OpenCL, 1miner reached 199.39 MH/s at 30 s and averaged 199.48 MH/s over 60 s.

With ten CPU workers, combined throughput over 60 seconds was 36.2% higher than Metal alone for Halite and 39.2% higher for Saltmill.

See [benchmark inputs, revisions and individual trials](BENCHMARKS.md).

The CPU and GPU share power and cooling capacity. Their standalone rates do not add up to combined throughput. Temperature, power and background load affect the results.

## Build from source

From the repository root, build Halite and add it to your current shell's `PATH`.

```sh
cargo build --release --locked
export PATH="$PWD/target/release:$PATH"
halite --help
halite --benchmark --backend both --seconds 30
```

The default CREATE2 benchmark uses one byte of demo init code (`0x00`), a zero salt prefix and counter 0 unless overridden. It searches real salts and keeps going after a match. The default duration is 15 seconds if you give no limit, or 300 seconds with optimisation enabled. Timing excludes pipeline compilation and includes finishing submitted batches.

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

## CREATE3 and factory salts

Choose the deployment method and the factory's salt rule independently. All modes support CPU, Metal, ranking, pattern searches, checkpoints and single-address checks with `--salt`.

**Use the raw salt when calling the factory.** Halite prints it as `Salt`, copies it with `s` and saves it as `best.salt`. A factory that hashes its input passes a different value to CREATE2. Halite shows that value as `Effective` and `best.effective_salt`. The Foundry verification command uses the effective salt.

### CREATE3

Pass the address of the contract that deploys the proxy. The following example uses a placeholder factory address.

```sh
factory=0x1111111111111111111111111111111111111111
halite --create3 --deployer "$factory" --prefix cafe
```

Halite computes the CREATE2 proxy address and then the address of its first CREATE at nonce 1. It scores the final address. The proxy appears separately as `best.proxy`. The target bytecode has no effect, so omit the `--init-code` options.

The default proxy matches [Solady](https://github.com/Vectorized/solady/blob/main/src/utils/CREATE3.sol), Solmate and CreateX. For another nonce-one proxy, supply `--proxy-init-code-hash` with the Keccak-256 hash of its creation bytecode. If your factory also transforms the salt, select the matching rule below.

### CreateX

`--createx` uses [CreateX](https://github.com/pcaversaccio/createx)'s explicit-salt entry points at `0xba5Ed099633D3B313e4D5F7bdc1305d3c28ba5Ed`. Override the address with `--deployer` for another deployment. Use `--caller` for the address CreateX actually sees as `msg.sender`, which may be another contract. Use `--chain-id` for cross-chain protection.

```sh
caller=0x1111111111111111111111111111111111111111
halite --createx --init-code 0x6001600c60003960016000f300 --caller "$caller" --prefix cafe
halite --createx --create3 --caller "$caller" --chain-id 8453 --prefix cafe
```

Halite builds the first 21 raw salt bytes and applies [CreateX's guard](https://github.com/pcaversaccio/createx/blob/main/src/CreateX.sol#L833-L857). Each row hashes the listed ABI words with Keccak-256.

| Options with `--createx` | First 20 bytes | Byte 21 | Hash input |
| --- | --- | --- | --- |
| None | Zero | `00` | `abi.encode(salt)` |
| `--caller` | Caller | `00` | `abi.encode(caller, salt)` |
| `--chain-id` | Zero | `01` | `abi.encode(chainId, salt)` |
| Both | Caller | `01` | `abi.encode(caller, chainId, salt)` |

The remaining 11 bytes contain three random bytes and the eight-byte counter. An explicit `--start` zeros those three bytes. A supplied `--salt-prefix` starts at byte one and must preserve the selected protections. To verify a raw salt, repeat the same caller and chain options. With neither option, Halite assumes any nonzero sender field differs from the actual caller and applies the unprotected rule. Halite does not predict CreateX's block-dependent, automatically generated salts.

### Custom salt derivation

For `keccak256(abi.encodePacked(fixedBytes, salt))`, supply the exact fixed bytes as hex with `--salt-hash-prefix` (alias `--derive-salt`). Use `0x` for `keccak256(salt)`. This works with CREATE2 or CREATE3. The separate `--salt-prefix` option still fixes bytes **inside** the raw salt.

```sh
# keccak256(abi.encodePacked(msg.sender, salt)) uses 20 address bytes.
halite --create3 --deployer "$factory" --salt-hash-prefix "$caller" --prefix cafe

# keccak256(abi.encode(msg.sender, salt)) uses a 32-byte address word.
word=$(cast abi-encode 'f(address)' "$caller")
halite --deployer "$factory" --init-code 0x60006000f3 --salt-hash-prefix "$word" --prefix cafe
```

The prefix accepts any number of complete bytes. Halite absorbs constant Keccak blocks before the search and keeps intermediate digests on the selected device. Plain CREATE2 takes one permutation per candidate. Standard CREATE3 and short derived-salt CREATE2 take two. Combining CREATE3 with a short derived salt takes three. A counter that fills or crosses a Keccak rate block needs one additional permutation. Reported rates count **salts per second** in every mode.

## Search modes

`--prefix`, `--postfix` and `--contains` accept 1–40 hex digits. `--pattern` also accepts `?` as a single-digit wildcard. All four allow an optional `0x`, ignore case and accept odd lengths. `--contains` checks every starting digit, including the second half of a byte.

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

By default, searches for a specific match stop at the first hit. In-flight batches finish so an earlier matching salt can still win. Ranking continues until stopped or a limit is reached. Use `--seconds 60` for active mining time or `--attempts 100000000` for an upper bound on the number of salts.

### Fixed patterns and alternatives

`--pattern` starts at the first address digit. Each `?` skips one digit. Omitted trailing digits are unrestricted. Quote patterns so your shell leaves the question marks intact.

Repeat either `--prefix` or `--pattern` up to eight times. Halite computes each address once and any alternative can win. The dashboard accounts for overlaps when computing the probability of a match. Ranking accepts one optional literal prefix. Substring searches run separately.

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

Ranked JSON results include `zero_run_digits` in both modes. The `score` field holds the active ranking score. The `leading_zeros` field counts whole zero bytes from the address start.

### How long should a search take?

These **mean** search times assume 435 million salts/s, close to the combined M1 Pro prefix benchmark above. Actual rates vary by hardware and search mode. With independent, uniformly distributed addresses, there’s about a 37% chance of no match after one mean search time. Estimates exclude startup and batch completion.

| Goal | Expected salts | Mean time |
| --- | ---: | ---: |
| `--prefix cafe --postfix beef` | 4.29 billion | 9.9 seconds |
| `--prefix 0000000000` | 1.10 trillion | 42 minutes |
| `--stop-zeros 6` anywhere | 7.61 billion | 17.5 seconds |
| `--stop-zeros 7` anywhere | 972 billion | 37 minutes |
| `--stop-zeros 8` anywhere | 153 trillion | 4.1 days |

For fixed ends the expected work is 16 raised to the number of distinct constrained digits. With no prefix, each byte has probability 1/256 of being zero. The dashboard accounts for the required prefix, including an odd final digit, when estimating the chance of reaching a threshold or beating the current record. It also accounts for overlaps in inclusion searches.

### How `--most-zeros` scoring works

An EVM address is **20 bytes** (40 hex digits). The salt and init-code hash are each 32 bytes. Count only complete, aligned `00` address bytes. Neither `0a` nor `a0` counts. Compare these fields in priority order.

1. Total number of zero bytes.
2. Connected pairs. Each maximal run of length *r* contributes *r* × (*r* − 1) / 2. Four connected zeros give six pairs, two separate runs of two give two pairs.
3. Number of zero bytes in runs touching either end, counting each byte once.
4. Number of leading zero bytes.

A lower counter wins a complete tie. The integer score is `(total << 18) | (pairs << 10) | (ends << 5) | leading`. A single extra zero wins over any combination of tie-breakers.

Halite independently recomputes every new record with a byte-oriented Keccak-256 implementation.

## Controls and saved results

The interactive dashboard opens when stdin, stdout and stderr are terminals. It shows live CPU and GPU throughput, elapsed time, total salts, thermal state, the current record, recent improvements and odds. Rates in MH/s are millions of salts per second.

At 80×24 or larger, the dashboard plots the exponential approximation to the wait for a hit. The marker tracks salts searched in units of expected work. After five means it stays at the right edge. The percentage shows how many equivalent runs would have hit by now. Each new salt still has the same chance of success. P50, P90 and P99 are total search times at the current smoothed rate. The mean also estimates the remaining wait at that rate.

Run `halite --mock` to preview the interactive dashboard with a looping 30-second synthetic session. It starts ten seconds in with populated charts. Mock mode skips miner setup, disables copying and writes no results. The example addresses and salts are unrelated.

Choose a dashboard palette with `--theme`. Use a theme name or its color alias. The default is `classic`. Preview each palette without mining.

```sh
halite --mock --theme classic    # or --theme green
halite --mock --theme rock-salt  # or --theme orange
halite --mock --theme himalaya   # or --theme pink
halite --mock --theme sea-salt   # or --theme blue
```

The same flag works on live and resumed runs. Set `NO_COLOR` to disable dashboard colors.

The combined, CPU and GPU throughput charts use independent scales. Use `--curve-style blended` for a shaded wait curve in true-color terminals. Braille is the default and is always used with `NO_COLOR`.

In ranked searches, the curve resets after each improvement unless you set a fixed `--stop-zeros` target. Milestones show the mean wait and the chance of reaching each threshold this session. ◆ marks the current best. “Beats” compares the record with runs of the same size, excluding ties.

| Key | Action |
| --- | --- |
| Space or P | Pause or resume |
| c | Toggle the gold cumulative probability line (0–100%) over the waiting-time curve |
| r | Switch between odds and the last 32 ranked records plotted by session time and logarithmic rarity |
| s | Copy best salt on macOS |
| a | Copy best address on macOS |
| o / Shift-O | Show the optimiser panel / start or lock tuning during a live run |
| l / x | Lock the best settings / restart tuning from defaults while keeping explicit limits |
| q, Esc or Ctrl-C | Finish submitted work and print a summary |

Use `--no-tui` for text progress or `--json` for one final JSON object on stdout. In JSON, `best` is null if no match was found. Read `best.salt` as a hex string to preserve all 32 bytes. Add `--output records.jsonl` to append each verified improvement. The log and checkpoint must be different files.

```sh
halite --init-code 0x00 --most-zeros --seconds 60 --checkpoint demo.json --output demo.jsonl
halite --resume demo.json --seconds 60 --output demo.jsonl
```

Use a fresh filename for `--checkpoint`. The checkpoint saves the deployment method, factory salt rule, salt prefix, search mode, next safe counter and best result. Halite updates it on improvements, roughly every 10 seconds, and at clean exit. Existing CREATE2 checkpoints remain compatible. A crash may repeat a little work. Resuming starts fresh session counters. Ranked searches keep the best result. Match searches continue looking for another hit. Pass new time, attempt, stop and output options when resuming.

The miner searches a 24-byte prefix followed by an unsigned big-endian 64-bit counter. Outside CreateX, ordinary runs randomize the prefix. Set `--start 0` for reproducibility or `--start 0x10000` to begin at another counter. An explicit start zeros unspecified bytes while preserving any CreateX guard. Set `--salt-prefix` to fix the first 0–24 raw bytes and zero any remaining free bytes. The two backends share one allocator and receive distinct ranges.

## Adaptive optimisation

Add `--optimise` (alias `--optimize`) to a search or benchmark to tune combined throughput while mining. The default remains fixed. Every trial uses the same allocator, search criteria, checkpoint and stopping limits. Short searches may finish before the first comparison.

```sh
halite --benchmark --optimise --backend both --seconds 300
halite --benchmark --optimise-once --max-threads 8 --no-tui
halite --init-code 0x00 --most-zeros --optimise --optimise-profile background
```

After 10 seconds of warmup, Halite measures a 15-second baseline. It tries a nearby configuration and then remeasures the previous one. Each change gets 2 seconds to settle before the next 15-second sample. A candidate must beat **both** surrounding measurements by more than 1%. The first decision takes about a minute. Pausing discards interrupted comparisons.

Halite adjusts active CPU workers, CPU batches (16K–256K), Metal batches (256K–8M), queue depth (1–8) and CPU/GPU duty cycles in 10 percentage point steps. The automatic load search stops at 25% or higher. A lower explicit cap stays fixed. A paced GPU uses one command at a time so it can idle between submissions. Device load percentages describe timing targets. Activity Monitor may show different utilisation.

- `--optimise-once` locks the best settings after a sweep without improvement. Mining continues until the normal stop condition. A time limit can end a sweep early.
- `--optimise` probes again roughly every three minutes after settling. Two consecutive samples more than 5% below the reference rate restart exploration.
- `--threads` and `--gpu-batch` pin those values. Use `--max-threads` instead of `--threads` for an adjustable pool with a ceiling.
- `--optimise-profile` sets CPU/GPU ceilings of 100/100% for `performance`, 85/90% for `balanced`, or 50/50% for `background`. Override either with `--max-cpu-load` or `--max-gpu-load` (1–100). These limits also work with fixed settings.
- `--optimise-reset` clears the matching cache entry and starts tuning. On clean exit after a completed comparison, Halite saves the best settings under `~/Library/Application Support/Halite/tuning/` on macOS. Entries are keyed by version, hardware, initial power source when available, workload, backend and limits. A new run measures the saved configuration afresh.

Press **o** for the panel and **Shift-O** to enable tuning during a run. Headless progress goes to stderr. With `--json`, the final `optimiser` object includes current and best settings, trial counts and rates in salts per second. The top-level `cpu_threads` is the pool size. Compare whole-run `salts_per_second` over repeated runs, since probing costs time and a local improvement may not improve the overall average.

## Performance and testing

See the [optimisation log](OPTIMISATIONS.md) for measured changes, rejected experiments and pending tests.

```sh
halite --benchmark --backend cpu --seconds 30 --no-tui
halite --benchmark --backend gpu --seconds 30 --no-tui
halite --benchmark --backend both --seconds 30 --no-tui
```

`--backend auto` uses both devices when Metal is available and explains any CPU fallback. `--backend both` and `--backend gpu` require Metal. GPU mode still uses the host to submit work, rank ties and verify records.

In auto and combined searches, CPU workers can begin while Metal compiles. Auto mode can finish before Metal is ready. Explicit `both` waits for successful initialization even if CPU workers already found a match. GPU-only runs and timed benchmarks wait for setup before starting the search clock.

If the Metal self-test fails, `auto` falls back to CPU. Explicit `gpu` and `both` runs fail.

By default Halite uses all logical CPU cores and submits up to four Metal commands at a time. Each command searches up to 2,097,152 salts. Set `--threads 6` to leave more CPU capacity for other tasks. Try `--gpu-batch 1048576` for quicker stops. Smaller batches can reduce throughput. Compare settings on the same machine after it has warmed up.

### Verification

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --release --locked --all-targets
# Run these additional tests in a macOS session with a visible Metal GPU.
cargo test --locked --test backends --test factories -- --ignored --test-threads=1
```
