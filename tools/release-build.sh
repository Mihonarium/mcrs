#!/usr/bin/env bash
# Run from a clean checkout. Use the same entry point for CI and local rebuilds.
set -euo pipefail
cd "$(dirname "$0")/.."
case "${1:-}" in
    solar-p1|rak4631|xiao-nrf52840|heltec-t096) target="$1-uf2" ;;
    heltec-v3|heltec-v4|heltec-wsl3) target="$1-bins" ;;
    *) echo "Expected a supported board ID" >&2; exit 2 ;;
esac

# Cargo fingerprints some local dependencies with their absolute paths
# before rustc's remapping runs. Use an identical source root for releases.
origin=$PWD
stage=/tmp/mcrs-release
if [[ -z ${PROFILE:-} ]]; then
    if [[ -n $(git status --porcelain --untracked-files=no) ]]; then
        echo "Commit tracked changes before building release images" >&2
        exit 1
    fi
    commit=$(git rev-parse HEAD)
    version=$(make --no-print-directory -s print-version)
    mkdir -m 700 "$stage"
    trap 'rm -rf -- "$stage"' EXIT
    git clone --quiet --local --no-hardlinks --no-checkout . "$stage"
    cd "$stage"
    git checkout --quiet --detach "$commit"
else
    version=$(make --no-print-directory -s print-version)
fi
unset CARGO_TARGET_DIR
SOURCE_DATE_EPOCH=$(git log -1 --format=%ct)
export SOURCE_DATE_EPOCH TZ=UTC LC_ALL=C CARGO_INCREMENTAL=0
export MCRS_ROOT="$PWD"
export RUSTC_WRAPPER="$PWD/tools/release-rustc.sh"
make VERSION="$version" "$target"
if [[ $PWD != "$origin" ]]; then
    mkdir -p "$origin/dist"
    cp dist/* "$origin/dist/"
    if [[ $target == *-uf2 ]]; then
        elf=platform/nrf52840/target/thumbv7em-none-eabi/release/mcrs-$1
        mkdir -p "$origin/${elf%/*}"
        cp "$elf" "$origin/$elf"
    fi
fi
