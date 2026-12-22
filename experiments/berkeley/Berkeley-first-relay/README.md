# First relay diagnosis

All runs are simulated. Use the preceding Berkeley-RF-audit.zip, its inputs, build versions and cumulative berkeley.patch first. Apply why.patch on top via git apply. Only the host simulator changes. Set D to this unpacked directory, MC to the stock source tree, and use the previously fetched map data in /tmp/berk. From the patched repo root, run

```sh
export PYTHONPATH="$PWD/tools/coverage"
sed '/^if .*== interference /,$d' tools/rings/compare.sh >tools/rings/diagnose.sh
cat >>tools/rings/diagnose.sh <<'END'
export MCRS_BRIDGE="$exe"
cd "$D"
python trace.py >log
python analyze.py
python why2.py
python scan.py >scans.csv
python two.py >two.csv
python summ.py
python compare.py
END
export D
bash tools/rings/diagnose.sh "$MC"
```

Trace files are regenerated locally. 780100–780119 are the 20 original random 40-house layouts, 812000–812079 independent follow-up. Reused the latter for a second exploratory treatment. No changes to power, air, external sources, client scan timing or random traffic from the local condition. One message per client, 30 s deadline, 39 indoor destinations. Output CSV order is nondeterministic. Columns are seed, relay scan ms or cpp, full messages, lowest per-house received count, successful recipient pairs, messages reaching nobody, aggregate transmitter ms, host error count (not comparable across arms).

scans.csv changes MCRS relay-only scan duration. cpp uses stock C++ shim with instantaneous busy signal. two.csv allows a single retry unless the sender hears two distinct physical transmitters, using simulator IDs unavailable as such to real clients. Same 8–16 s retry timer. No change to packet format. Any firmware implementation needs to evaluate path identifiers and ambiguity. Both CSVs contain paired conditions per layout. compare.py reports deltas with layout bootstrap intervals (20 or 80 independent units). No model uncertainty included. Trace counts include separate repeats of an original and classify distinct forwarding roofs. Roof mask excludes the origin house's own roof.
