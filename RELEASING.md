# Releasing Halite

## One-time setup

- Confirm the package name is available on crates.io or owned by the release account.
- Create a public, initialized `reednaa/homebrew-tap` repository with a writable default branch.
- Configure the GitHub Actions `release` environment for protected version tags only. Restrict tag creation to maintainers and review the tagged workflow before approval.
- Set `CARGO_REGISTRY_TOKEN` in that environment with permission to publish Halite. The first release requires new-crate permission. Replace that token with one scoped to Halite updates after the first release.
- Set `HOMEBREW_TAP_TOKEN` to a fine-grained token with contents write access only to the tap repository.

## Cut a release

Update Cargo.toml and Cargo.lock together. Confirm README installation instructions
and benchmark claims match the release. From a clean checkout on Apple Silicon run

```sh
cargo test --locked --test backends -- --ignored --test-threads=1
cargo publish --dry-run --locked
```

Review the macOS and Linux checks. Hosted runners may lack a Metal device, so
repeat the hardware tests locally for each release. Tag the reviewed commit on
main with its exact manifest version. Pushing the tag starts public publication.

```sh
git tag -a v0.1.0 -m "Halite 0.1.0"
git push origin v0.1.0
```

The workflow compares median single-thread CPU throughput over three alternating
three-second runs against the source build and, when present, the previous version
tag. Investigate drops over 15% and rerun on an idle host to check for noise.
Only stable three-component versions are supported. The macOS binary is not
Developer ID signed or notarized.

After publication, verify the release archive checksum and run
`brew install reednaa/tap/halite` and `brew test reednaa/tap/halite` on Apple Silicon.
If a downstream job fails, rerun only failed jobs. Check crates.io before retrying
a failed publish. Published versions cannot be overwritten. If the upload succeeded,
recover the archive and formula from the apple-silicon artifact and finish the
remaining distribution steps manually.
