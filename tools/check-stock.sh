#!/usr/bin/env bash
# Exercise a local MeshCore C++ checkout at both ends of a fixed MCRS relay chain.
set -euo pipefail
src=$(cd "${1:?supply a MeshCore source checkout}/src" && pwd)
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
# Unused stock hashing code is discarded by
# the linker. The declaration has no implementation, so accidental use fails.
cat >"$work/SHA256.h" <<'HEADER'
struct SHA256 {
    void update(const void *, size_t);
    void finalize(void *, size_t);
};
HEADER
echo 'class Stream;' > "$work/Stream.h"
"${CXX:-c++}" -std=c++17 -ffunction-sections -Wl,--gc-sections -I"$work" -I"$src" \
    "$src"/{Packet,Dispatcher,Mesh,helpers/StaticPoolPacketManager}.cpp tools/stock-relay.cpp -o "$work/codec"
for kind in ack group; do
    for width in 1 2 3; do
        "$work/codec" "$kind" "$width" emit > "$work/$kind-$width.in"
    done
done
MCRS_CODEC_DIR="$work" cargo test --locked -p mcrs-repeater --lib \
    repeater::sim::scenarios::stock_endpoints -- --exact
for kind in ack group; do
    for width in 1 2 3; do
        "$work/codec" "$kind" "$width" verify < "$work/$kind-$width.out"
    done
done
