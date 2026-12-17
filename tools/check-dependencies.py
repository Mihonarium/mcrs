"""Run from the repository root, using Python >= 3.11 and the tools pinned in CI."""
import json
from pathlib import Path
import subprocess
import sys
import tomllib

# Version-specific debt from the initial scan. Remove entries when upgrading.
# The MQTT TLS stack still uses elliptic-curve 0.13 and crypto-bigint 0.5.
TLS = {("crypto-bigint", "0.5.5", "RUSTSEC-2026-0387")}
HAL = {("heapless", "0.8.0", f"RUSTSEC-2026-{i:04}") for i in range(574, 583)}
DEBT = {
    ".": TLS,
    "platform/nrf52840": {("bare-metal", "0.2.5", "RUSTSEC-2026-0110")},
    "platform/esp32": HAL | TLS | {
        ("paste", "1.0.15", "RUSTSEC-2024-0436"),
        ("unsafe-libyaml", "0.2.11", "RUSTSEC-2024-0449"),
    },
}

# cargo-vet treats Git sources as first-party. Require explicit review here.
REV = "15332dab3b4dd39d809990b712cf3ce1f73b14a9"
SOURCES = {
    "registry+https://github.com/rust-lang/crates.io-index",
    f"git+https://github.com/lora-rs/lora-rs?rev={REV}#{REV}",
}


def check_sources(lock):
    for package in tomllib.loads(lock.read_text())["package"]:
        if "source" in package and package["source"] not in SOURCES:
            raise ValueError(f"{lock}: unexpected source for {package['name']}")


def findings(report):
    for entry in report["vulnerabilities"]["list"]:
        yield entry
    for warnings in report["warnings"].values():
        yield from warnings


def check_report(report, allowed):
    if not report["database"]["advisory-count"] or report["settings"]["ignore"]:
        raise ValueError("Missing advisories or injected cargo-audit ignores")
    passed = True
    for entry in findings(report):
        pkg = entry["package"]
        advisory = entry.get("advisory") or {}
        key = pkg["name"], pkg["version"], advisory.get("id", entry.get("kind"))
        known = key in allowed
        level = "warning" if known else "error"
        print(f"::{level}::{' '.join(map(str, key))} {advisory.get('title', '')}")
        passed &= known
    return passed


def check(directory):
    print(f"Checking {directory}", flush=True)
    manifest = str(Path(directory) / "Cargo.toml")
    lock = Path(directory) / "Cargo.lock"
    check_sources(lock)
    subprocess.run(["cargo", "deny", "--manifest-path", manifest, "--locked",
                    "--all-features", "check", "sources"], check=True)
    subprocess.run(["cargo", "vet", "--manifest-path", manifest, "--locked",
                    "--frozen"], check=True)
    result = subprocess.run(["cargo", "audit", "--format", "json", "--file", lock],
                            stdout=subprocess.PIPE)
    report = json.loads(result.stdout)
    if result.returncode and not (result.returncode == 1 and report["vulnerabilities"]["list"]):
        result.check_returncode()
    return check_report(report, DEBT[directory])


if __name__ == "__main__":
    sys.exit(0 if all([check(directory) for directory in DEBT]) else 1)
