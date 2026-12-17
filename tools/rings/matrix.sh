#!/usr/bin/env bash
set -euo pipefail
mkdir "$2"
run_suite() {
    local label=$1
    shift
    python3 tools/rings/run.py "$exe" "$@" --workers "${WORKERS:-6}" > "$out/$label.csv"
}
exe=$1
out=$2
run_suite default size cpp off stock adaptive pair
for suite in size shape load; do
    run_suite "$suite" "$suite" cpp off guard stock adaptive pair alternating stockpair secondary --hops 16
done
run_suite real real cpp stock adaptive pair stockpair --seeds 8 --start 40 --hops 16
run_suite cause cause cpp stock adaptive ab-delay ab-priority ab-backoff ab-priority-backoff ab-delay-backoff ab-delay-priority ab-delay-backoff-priority --seeds 40 --rounds 30 --hops 16
for ms in 0 5 12; do
    run_suite "rx$ms" cause cpp stock adaptive ab-rx ab-delay-priority --rx-guard --scan-ms "$ms" --seeds 40 --rounds 30 --hops 16
done
field=(field cpp stock rotate mixedpair --seeds 12 --start 80 --rounds 10 --hops 16)
run_suite field "${field[@]}"
run_suite guarded "${field[@]}" --rx-guard --scan-ms 5
run_suite extra field guard adaptive stockpair secondary --seeds 12 --start 80 --rounds 10 --hops 16 --rx-guard --scan-ms 5
python3 tools/rings/summarize.py "$out"
