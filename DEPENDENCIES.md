# Dependency checks

Run `python3 tools/test-dependencies.py` and `python3 tools/check-dependencies.py`
from the repository root with Python 3.11+, Rust and the three tools pinned in
[the workflow](.github/workflows/dependencies.yml). CI runs on pull requests,
main pushes and weekly. Firmware builds have independent lockfiles, so every
dependency change needs checking in the root, ESP32 and nRF52840 graphs.

* cargo-deny restricts registries and Git sources. The policy separately pins
  the exact lora-rs revision, since cargo-vet normally treats Git sources as
  first-party. Review the upstream diff before changing that revision.
* cargo-vet's initial exemption lists record the existing review backlog.
  **None of those exemptions is an audit.** The criteria on exemptions are
  the missing requirements. New versions require review. Inspect changes with
  `cargo vet diff` and record a certification only after reviewing the source.
  Use `--manifest-path platform/nrf52840/Cargo.toml` or the equivalent ESP32
  path for the board stores. Avoid regenerating exemptions to make CI green.
* cargo-audit reports every finding, including yanks. New findings fail CI.
  Known debt remains visible as warnings, limited to exact workspace, package,
  version and advisory ID. Remove each allowance when its dependency changes.
  For the strict result run `cargo audit --file <path-to-Cargo.lock> --deny warnings`.
* Rust forbids unsafe code in the protocol, repeater, SX1262 and SSD1306
  libraries. This does not extend to transitive code, board entry points or HALs.

## Initial review backlog

* Workspace MQTT and ESP32 use embedded-tls 0.19 and elliptic-curve 0.13.
  Migrating this stack is necessary to move crypto-bigint 0.5.5 to the
  patched series for RUSTSEC-2026-0387. The nRF52840 graph excludes it.
* ESP32 still uses heapless 0.8 through esp-sync and embassy-sync, with
  RUSTSEC-2026-0574 through 0582. Upgrade this chain when compatible.
  Disabling unused USB HID on nRF52840 dropped this older version there.
* bare-metal (nRF52840), paste and unsafe-libyaml (ESP32) have maintenance
  warnings. Track upstream replacements.

Lockfile membership alone does not establish whether affected functionality
runs on a board. A passing check means no new findings under this policy.
