#!/usr/bin/env bash
# Host-only comparison. No C++ sources or hooks are added to a firmware build.
set -euo pipefail
src=$(cd "${1:?path to MeshCore repeater-v1.19.0}/src" && pwd)
shift
root=$(cd "$(dirname "$0")/../.." && pwd)
host=$root/tools/rings/host
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$root"
mkdir "$work/tree"
tar -cf - --exclude=target Cargo.toml Cargo.lock rust-toolchain.toml profiles board protocol repeater platform fuzz | tar -xf - -C "$work/tree"
python3 "$host/prepare.py" "$work/tree"
"${CXX:-c++}" -O2 -std=c++17 -Wno-deprecated-declarations -shared -fPIC -I"$host" -I"$src" \
  "$src"/{Packet,Dispatcher,Mesh,helpers/StaticPoolPacketManager}.cpp "$host/relay.cpp" \
  -lcrypto -Wl,--no-undefined -o "$work/libstock.so"
# Keep host-instrumented Cargo artifacts isolated even when the caller shares a target directory.
export CARGO_TARGET_DIR="$work/target"
export LIBRARY_PATH="$work${LIBRARY_PATH:+:$LIBRARY_PATH}"
export LD_LIBRARY_PATH="$work${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export MCRS_PROFILE="$root/tools/congestion/bay.conf"
cd "$work/tree"
cargo test --release --locked -p mcrs-repeater --lib --no-run --message-format=json >"$work/build.jsonl"
exe=$(python3 -c 'import json,sys
[path]=[x["executable"] for x in map(json.loads,sys.stdin) if x.get("executable")]
print(path)' < "$work/build.jsonl")
cd "$root"
if [[ ${1:-} == outage-siting ]]; then shift; python3 tools/coverage/outage_siting.py "$exe" "$@"; exit 0; fi
if [[ ${1:-} == path-repair ]]; then shift; python3 tools/coverage/path_repair.py "$exe" "$@"; exit 0; fi
if [[ ${1:-} == connected-layouts ]]; then
    shift
    python3 tools/coverage/connected_layouts.py "$exe" "$@"
    exit 0
fi
if [[ ${1:-} == interference ]]; then shift; python3 tools/coverage/interference.py "$exe" "$@"; exit 0; fi
if [[ ${1:-} == fallback ]]; then
    shift
    python3 tools/coverage/fallback.py "$exe" "$@"
    exit 0
fi
if [[ ${1:-} == joint ]]; then
    shift
    python3 tools/coverage/joint.py "$exe" "$@"
    exit 0
fi
if [[ ${1:-} == link-budget ]]; then
    shift
    python3 tools/coverage/link_budget.py "$exe" "$@"
    exit 0
fi
if [[ ${1:-} == berkeley ]]; then
    shift
    python3 tools/coverage/berkeley.py "$exe" "$@"
    exit 0
fi
if [[ ${1:-} == houses ]]; then
    shift
    python3 tools/coverage/houses.py "$exe" "$@"
    exit 0
fi
if [[ ${1:-} == local ]]; then
    python3 tools/coverage/stock_local.py "$work/libstock.so"
    exit 0
fi
if [[ ${1:-} == endurance ]]; then
    python3 tools/coverage/endurance.py "$exe"
elif [[ ${1:-} == coverage ]]; then
    shift
    python3 tools/coverage/sweep.py "$exe" "$@"
elif [[ ${1:-} == matrix ]]; then
    bash tools/rings/matrix.sh "$exe" "${2:?new output directory}"
else
    python3 tools/rings/run.py "$exe" "$@"
fi
