# Releasing Halite

## One-time setup

- Confirm the package name is available on crates.io or owned by the release account.
- Configure the GitHub Actions `release` environment for protected version tags only. Restrict tag creation to maintainers and review the tagged workflow before approval.
- Set `CARGO_REGISTRY_TOKEN` as a secret in that environment with permission to publish Halite. The first release requires new-crate permission. Replace that token with one scoped to Halite updates after the first release.
- For Homebrew updates, store the private SSH key in the `release` environment as
  `HOMEBREW_TAP_SSH_KEY`. Add its public key as a write-enabled deploy key
  on [reednaa/homebrew-tap](https://github.com/reednaa/homebrew-tap).

## Cut a release

Update Cargo.toml and Cargo.lock together. Confirm README installation instructions
and benchmark claims match the release. From a clean checkout on Apple Silicon run

```sh
cargo test --locked --test backends -- --ignored --test-threads=1
cargo publish --dry-run --locked
```

Review the macOS and Linux checks. Hosted runners may lack a Metal device, so
repeat the hardware tests locally for each release. Tag the reviewed commit on
main with its exact manifest version. Pushing the tag alone does not publish the crate.

```sh
git tag -a v0.1.1 -m "Halite 0.1.1"
git push origin v0.1.1
```

In GitHub Releases, choose **Draft a new release**, select the tag and generate
release notes. Leave the pre-release box unchecked. Click **Publish release**
when ready. You can also create and publish the release in one step with
`gh release create v0.1.1 --verify-tag --generate-notes`.

Publishing makes the GitHub Release public immediately. The workflow skips
drafts and pre-releases. For a stable release it checks the tag against
Cargo.toml, runs verification on Linux and macOS, then publishes to crates.io
after any required environment approval. It attaches the Apple Silicon archive
and checksum to the existing release.
The release must allow asset uploads after publication.

After the upload, the `homebrew` job updates the tap using the archive's SHA-256.
Approve the job if the release environment requires it. If this step fails,
rerun just that job. It skips versions already in the tap and older releases.
Verify on Apple Silicon with `brew update`, then install or upgrade
`reednaa/tap/halite` and run `brew test reednaa/tap/halite`.

The workflow compares median single-thread CPU throughput over three alternating
three-second runs against the source build and, when present, the previous version
tag. Investigate drops over 15% and rerun on an idle host to check for noise.
Only stable three-component versions are supported. The macOS binary is not
Developer ID signed or notarized.

After publication, download the archive and its checksum to the same directory
and run `shasum -a 256 -c halite-0.1.1-aarch64-apple-darwin.tar.gz.sha256`
using the released version number.

If a job fails, rerun only failed jobs. Check crates.io before retrying a failed
publish. Published versions cannot be overwritten. If the crate is already live,
recover the archive and checksum from the `apple-silicon` artifact and attach
any missing files to the GitHub Release.
