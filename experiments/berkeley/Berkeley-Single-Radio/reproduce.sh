#!/usr/bin/env bash
# Run at root of a fresh checkout of 5cb46a20fb6963c21a0d8baa445fe2fa7b9a7499.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
: "${MC:?set absolute stock source directory}" "${GEO:?set absolute geography directory}"
export RUSTUP_TOOLCHAIN=1.100.0
git apply "$here/single-radio.patch"
bash tools/coverage/fetch_berkeley.sh "$GEO"
base=$PWD
(cd "$GEO"; sha256sum -c "$base/tools/coverage/berkeley-data.sha256")
mkdir reproduced
sed '/^if .*outage-siting/,$d' tools/rings/compare.sh >tools/rings/reproduce-single.sh
cat >>tools/rings/reproduce-single.sh <<'END'
run() { python3 tools/coverage/full_trial.py "$exe" "$GEO" "$@"; }
run 951700 4 stock base select >reproduced/full.csv
run 951800 5 stock base select stock_native native native_select >reproduced/native.csv
run 951900 4 stock_native_wire native_wire native_select_wire native_select_wire_backup >reproduced/wire.csv
run 952200 5 stock_native_wire native_wire native_select_wire native_select_wire_fixedB native_select_wire_hop10 native_select_wire_hop30 >reproduced/single.csv
run 952200 5 native_select_wire_hop10_sham native_select_wire_hop30_sham >reproduced/sham.csv
run 952200 5 native_select_wire_quiet native_select_wire_backup native_wire_backup >reproduced/cause.csv
END
export GEO
bash tools/rings/reproduce-single.sh "$MC"
python3 "$here/summary.py" reproduced/*.csv
