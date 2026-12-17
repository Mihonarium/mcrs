#!/usr/bin/env bash
set -euo pipefail
out=${1:?supply a directory for the Census files and terrain tiles}
mkdir -p "$out"
fetch() {
    if [[ ! -f "$out/$1" ]]; then
        curl -fsSL --retry 3 "$2" -o "$out/$1.part"
        mv "$out/$1.part" "$out/$1"
    fi
}
fetch blocks.zip https://www2.census.gov/geo/tiger/TIGER2024/TABBLOCK20/tl_2024_06_tabblock20.zip
fetch places.zip https://www2.census.gov/geo/docs/maps-data/data/baf2020/BlockAssign_ST06_CA.zip
for x in 1312 1313 1314; do
    for y in 3162 3163 3164; do
        fetch "$x-$y.png" "https://s3.amazonaws.com/elevation-tiles-prod/terrarium/13/$x/$y.png"
    done
done
