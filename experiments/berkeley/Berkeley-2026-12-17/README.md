# Berkeley check-ins · 2026-12-17

## Decision

Do not change forwarding defaults. A wired view of the roof at one house
helped a little. For ordinary layouts the change versus compact MCRS with
one missing-echo retry was +0.74 percentage points (paired seed bootstrap
95% interval +0.36 to +1.17). Selection beat uniformly random placement by
0.57 points. An upstream C++ relay fixture with the same client retry rule
scored 2.35 points above the new arm. No claim about field performance.

| Ordinary condition | All by 30 s | Worst house by 30 s | Incomplete of 2,880 | None reached | Total TX seconds |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stock relay, no retry | 63.53% | 64.90% | 1,029 | 339 | 12,410.951 |
| Stock relay, echo retry | 69.34% | 71.30% | 861 | 120 | 13,708.541 |
| MCRS compact + echo retry | 66.25% | 69.45% | 939 | 102 | 13,660.155 |
| Same + one selected view | 66.99% | 69.80% | 915 | 102 | 13,660.155 |
| Same + all roof views | 69.36% | 70.75% | 850 | 102 | 13,660.155 |

Percentages average layouts equally, including equal weight per size.
Absolute counts and total TX sum over all originals, weighting larger groups
more. Worst is the minimum receiving fraction among houses within a run.
TX is summed across transmitters including overlap. Prior drill cost is
excluded. An additional ordinary calibration drill over all layouts cost
13,724.685 TX seconds. Only use this if paired logs are already available
or collecting them is independently worthwhile.

Of 939 ordinary failures, 102 reached no other home even with roof views,
582 missed exactly one home on both receivers by deadline, 166 missed two
or more on both but reached some home, and 89 were fully recoverable by
wired roof views (24 recovered by the selected site). Some of the 582 may
also need a roof view elsewhere. The home with most sole misses in the
preceding drill was the sole miss in 520 of those 582 cases. That is an
exploratory, message-weighted observation. In 68 of 120 earlier layouts
there was a candidate, and in 50 that candidate recurred at least once.
Under one random roof outage the corresponding count was 497/689 messages.
Fixed model links across windows may strongly inflate predictability.
Next compare placing a backup relay for that recurring destination with
a random and an existing terrain-planned site at equal hardware cost. Vary
link scatter between drill and evaluation and count outage losses.

## Scope

The patch is private and optional. It adds a host-side selector, trace
capture and scoring. No firmware, air format or settings are changed. An
existing MCRS USB terminal at one site is the assumed secondary display.
Use display_site.py on a complete prior drill CSV, one original per site.
Columns are source,receiver,indoor_ms,roof_ms with zero-based integer site
IDs, no self rows and delays from original submission including retries.
Leave a receipt blank only for a known miss. Missing observations invalidate
the drill. The terminal must be powered, connected and usable by the
resident. The simulation counts RF reception with 500 ms extra wired delay.
It does not emulate serial loss, inbox overflow or a person noticing a
message. Stock handset software does not automatically show USB messages.

For the one-site arm select the site with most earlier check-ins where it
was the only indoor miss and its own roof heard the message. Break ties by
total recoverable deliveries, then lower indoor receipts, then lowest ID.
if_one_required is this fixed-budget rule. site abstains if the drill showed
zero possible gains. This occurred in 50 ordinary layouts. Abstaining there
would recover 21 rather than 24 messages. investigate_roof_link identifies
the top combined-radio miss site for the next experiment. Neither uses
evaluation outcomes. random is the exact mean over all one-site choices.
all is an upper bound for this wired design. These rescore identical RF
traces, so no airtime difference or degradation is possible by construction.

## Simulation

Base b09af35c955f8d79df8086a0aaac7b53ff352a8a from Mihonarium/mcrs,
tree ce69c123a980a0151585ed2762c5b7522c7f1415. Follow BERKELEY.md
for weighted 2020 Census housing draws and Mapzen terrain. Confirmed 1,219
blocks with 52,331 units. No actual addresses or field samples. Use
LINK-BUDGET.md high_tx, fixed 22 dBm roofs and 14 dBm indoor transmitters,
10 dB indoor endpoint penalty, −115 dBm noise. Shielded adds 18 dB for one
uniform random indoor radio in both directions (stress assumption, no
building map). Noisy uses −109 dBm. Outage removes all links of a uniform
random roof after normal calibration. Scenarios are separate. No assumptions
about their real incidence. Aggregate interference, retries and background
traffic use the repository model. Stock is the MeshCore repeater-v1.19.0
C++ core fixture with simulated drivers, 16-hop limit and synthetic group
frames. It does not run a stock phone app. All arms use 32-byte ciphertext
and random starts in 5N seconds. stock_retry and best use one new packet
after 8–16 seconds without an echo, with the original deadline. best is
MCRS congestion off with compact_echo from LINK-BUDGET.md, the earlier
indoor benchmark. The later roof-origin experiment has different endpoints.

24 new layout seeds 27100–27123 each with 8/16/24/32/40 houses. Layouts
are nested by seed. Use seed +100000 for calibration traffic, +200000 for
evaluation. Keep mean links fixed. Each size-seed pair has 3 calibration
windows and 4 scenarios × 3 evaluation windows, or 1,800 RF runs total.
The outage uses the ordinary calibration. 10,000 percentile bootstrap draws
resample the 24 seeds together across sizes. Uncertainty is conditional on
the model. The summary n=0 means equal layout weights across all sizes.
Paired deltas in points, wins/losses against best. No source queue drops.

97 MCRS packet-error events including 46 in calibration. All 28 affected
size-seed groups were reproduced exactly with a line marker at every
context.record_packet_error() in the instrumented app/mod.rs. All markers
were line 1445. Simulated channel_status and transmit cannot return driver
errors, leaving exhausted busy-channel checks (16 attempts). These counts
are neither 97 lost originals nor comparable to stock's uninstrumented
counter. No runs were excluded. See audit.csv (calibration repeated for
outage), error-groups.txt and diagnostic.patch against the host-prepared
temporary tree. The Rust source diagnostic is separate from the study patch.

## Reproduction

Use the pinned tree, Rust 1.100.0, Python 3.12, numpy 2.3.5, Pillow 13.0.0,
requirements from tools/coverage and the host build dependencies in
BERKELEY.md. MC points at the upstream repeater-v1.19.0 checkout.
The results archive already contains all receipt traces for offline scoring.

```sh
git apply /path/to/fallback.patch
bash tools/coverage/fetch_berkeley.sh /tmp/berk
bash tools/rings/compare.sh "$MC" fallback /tmp/berk /tmp/new-output
python tools/coverage/fallback_summary.py /tmp/new-output
python tools/coverage/fallback_audit.py /tmp/new-output
python -m unittest discover -s tools/coverage
python tools/coverage/display_site.py /path/to/drill.csv
```

input.sha256 covers the Census ZIPs and terrain tiles. runs.csv has per-arm
scores. traces.jsonl stores first arrivals and queue/RF counters. IDs below
N are indoor, IDs N to 2N−1 are roofs. For tests including the virtual
serial bridge set MCRS_BRIDGE to the host test binary and use the matching
LD_LIBRARY_PATH. No radio, deployment or external publication involved.
