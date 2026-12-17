# Verifying a firmware release

The Build Images workflow signs version-tag pushes in the upstream repository
after all seven board builds succeed. It uses GitHub's keyless Sigstore build
provenance. The signing job downloads data only and never runs the firmware
build scripts. PRs, profiles, main branch builds and manual builds are unsigned.

For releases built with this workflow, verify the exact file you will flash.
Use a recent GitHub CLI and obtain the expected tag and full source commit
from a trusted checkout. Set `IMAGE`, `TAG` and `COMMIT` first.

```sh
gh attestation verify "$IMAGE" --repo neilalexander/mcrs \
  --signer-workflow neilalexander/mcrs/.github/workflows/build-images.yml \
  --source-ref "refs/tags/$TAG" --source-digest "$COMMIT" \
  --deny-self-hosted-runners
```

Maintainers should protect version tags and publish the unmodified images
and the two files from the `release-evidence` Actions artifact. These are
`SHA256SUMS` and `provenance.jsonl`. To use that bundle, add
`--bundle provenance.jsonl` to the verification command. All individual
images and the manifest are attested. Verify before installing. This checks
the build identity and source revision. It does not enforce signatures at
boot or establish the safety of the source.

## Independent rebuild

Use two fresh Linux x86-64 checkouts of the same commit with tags fetched.
The release helper stages the committed sources at `/tmp/mcrs-release` because
Cargo fingerprints local dependencies using absolute paths. Run one build
at a time on a machine with a writable, executable /tmp. An existing staging
directory causes a safe failure. Custom profiles build in place.
Keep the default profile and avoid ambient build overrides. Release builds
use the pinned Rust compiler, locked Cargo dependencies, the Git commit
timestamp, path remapping and deterministic DFU ZIP metadata. Use the
Ubuntu 24.04 tool versions from the release job to minimize host differences.
Host packages and transitive tool dependencies are not hermetically pinned.

For Solar P1, install rustup, Python 3, make and binutils-arm-none-eabi.

```sh
rustup target add thumbv7em-none-eabi
bash tools/release-build.sh solar-p1
sha256sum dist/*.uf2
```

Compare the result with the verified release file. Other nRF boards accept
their matrix IDs. To recreate a legacy DFU ZIP, run the workflow's
`adafruit-nrfutil` packaging command with the same input basename, followed by
`python3 tools/canonical-dfu.py PATH_TO_ZIP`.

For ESP32-S3, first install the pinned Xtensa toolchain as `esp` and espflash
as specified in Build Images. Run `bash tools/release-build.sh heltec-v3`
(or another Heltec ESP board ID) and compare both `dist/*.bin` files.
