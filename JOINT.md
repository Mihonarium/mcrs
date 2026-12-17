# Berkeley group delivery trials

This is a research branch. Existing defaults remain unchanged. No trial used
hardware. Start with [BERKELEY.md](BERKELEY.md) for inputs and
[LINK-BUDGET.md](LINK-BUDGET.md) for model uncertainty.

## Measurement

One original check-in per rooftop, uniformly timed over five seconds per
house on average. A 40-house run sends 40 originals over a 200-second window.
Each roof also has an indoor receiver. The primary endpoint is delivery to
the other roofs. Each sender is excluded from its own denominator. The
host sees successful simulated RF receptions before USB buffering and polls
in 250 ms steps. Control, retransmission and parity packets enter the same
transmit queues and RF model as original traffic. USB delay, host outages,
physical installations, specific interferers and P1-Pro RF performance
remain unvalidated. The baseline is MCRS with ordinary group flooding.

The model samples housing-weighted Berkeley census geography and terrain.
The two scenarios reuse locations. They assume 22 dBm roof transmit power,
+1 dB net antenna gain at each roof, 14 dBm handhelds, 10 dB indoor penalty,
62.5 kHz bandwidth and SF7 unless specified. Noise floors of −115 and −109
dBm are sensitivity assumptions. A second radio uses the same static links
and an independent random stream. Both radios listen at every site with
perfect isolation and no bridging. This likely overstates diversity.

## Holdout results

Twelve new layouts per noise setting, 480 originals each. Reach is the
fraction of intended roof deliveries by 30 seconds. All is the fraction of
originals reaching every other roof by then. Seconds sum transmitter airtime
across all radios per original, including overlapping transmissions.

| Mode | Reach −115 | All −115 | Seconds −115 | Reach −109 | All −109 | Seconds −109 |
|---|---:|---:|---:|---:|---:|---:|
| Base | 93.87% | 55.21% | 4.60 | 90.92% | 35.83% | 4.51 |
| One retry without echo | 96.12% | 56.67% | 4.72 | 93.80% | 36.46% | 4.68 |
| Split senders over two radios | 94.75% | 58.13% | 4.62 | 94.62% | 36.25% | 4.68 |
| Duplicate over two radios | 96.12% | 61.04% | 9.17 | 94.11% | 47.29% | 9.05 |
| Requests | 91.75% | 53.54% | 6.07 | 90.47% | 36.04% | 6.21 |
| Requests plus parity | 91.26% | 53.33% | 7.65 | 89.89% | 36.04% | 7.66 |
| Sparse offers and parity | 92.58% | 53.13% | 4.96 | 91.93% | 37.08% | 4.97 |

A randomized retry 8–16 seconds later uses a fresh timestamp. An echo only
proves one neighbor repeated the message. A retry can appear twice in chat.
It improved reach in 7/12 and 10/12 layouts respectively. Duplicate delivery
takes the earliest receipt on either band, so it cannot regress in this
idealized model. Treat the layouts as paired observations. Individual
messages share links and collisions. Avoid extrapolating small differences.

## Reproduce

Use the dependencies and terrain fetch in BERKELEY.md and the MeshCore
repeater-v1.19.0 checkout in MC. Run each suite separately.

```sh
bash tools/rings/compare.sh "$MC" joint /tmp/berkeley >main.jsonl
bash tools/rings/compare.sh "$MC" joint /tmp/berkeley --adaptive >eval.jsonl
bash tools/rings/compare.sh "$MC" joint /tmp/berkeley --holdout >check.jsonl
for study in main eval check; do
  python tools/coverage/joint_summary.py "$study.jsonl" >"$study.csv"
done
python tools/coverage/site_report.py check.jsonl >sites.csv
python -m unittest discover -s tools/coverage
bash tools/coverage/stock-frame.sh "$MC"
```

The first two suites use 8, 24 and 40 homes and seeds 1110–1113.
The holdout uses 40 homes and seeds 1300–1311. The 576 simulator runs
include 48 calibration runs. The 552 output records exclude calibration
and include 24 derived adaptive SF selections. Raw heard and indoor maps
use zero-based sender IDs and milliseconds. sites.csv uses one-based IDs.
The worst column averages each layout's worst receiver. A secondary run
combines with base for dual. Two disjoint sender halves combine for split.

Adaptive trials learn from a preceding window and change timing and fading
for evaluation. policy.py caches successful last-hop links, checks directed
reachability under each single relay outage before pruning, tests 14/18/22
dBm per roof and chooses SF7 or SF8 for the group. Relay IDs come from
simulation. Live path hashes can collide. This is relay selection, with no
source-routed multicast. Power, spreading factor, retry and dual-radio
changes are experiments only. No tool automatically retunes radios.
At 40 homes and −115 dBm the relay selection reduced summed airtime from
4.56 to 3.83 seconds but all-roof delivery fell from 68.75% to 68.13%.
Only one of four layouts pruned any relays. No default change is warranted.

## Optional USB host extensions

Follow [TDMA.md](TDMA.md) for keys and state. Use an isolated test group.
For example, launch one coordinator per radio with persistent per-site state.

```sh
python tools/coverage/coordinate.py /dev/ttyACM0 --name H1 --key channel.hex \
  --coord-key coordination.hex --state h1.json --compact 16 --recovery requests
```

Use /code safe or /code help for readable short stock texts. With compact
16, name plus text fits nine UTF-8 bytes. Use /status for cache counters.
Recovery replaces scheduling for this session. Requests exchange up to four
keyed message IDs, request missing items from a peer and return original
group text one hop. Successful request peers receive a five-minute preference.
A reply can come from another peer. Idle waits for nine seconds without
ordinary messages. Parity adds pairwise XOR of two single-block ciphertexts.
One surviving member and the parity packet can restore the other.
Control traffic is capped at six submissions per minute per participant.
Group keys allow insider impersonation. Shared coordination keys authenticate
control records with a 128-bit MAC and a persistent sequence high-water mark.
Upstream C++ decodes the envelope. Understanding the extension requires the
host helper. Stock phones do not automatically receive local repairs.

## Field protocol

Use distinct numeric site IDs, synchronized host clocks, identical settings
and a dedicated channel key. Record antenna, mounting height, orientation,
firmware, actual power setting and location separately. Use one USB owner.
Start listeners first. Stagger probe senders to avoid synchronized collisions.

```sh
python tools/coverage/survey.py record /dev/ttyACM0 --site 1 --key channel.hex --seconds 900 --log one.jsonl
python tools/coverage/survey.py record /dev/ttyACM1 --site 2 --key channel.hex --seconds 720 --send 20 --interval 30 --log two.jsonl
python tools/coverage/survey.py merge one.jsonl two.jsonl >probes.csv
python tools/coverage/weak_sites.py one.jsonl two.jsonl >links.csv
```

Reverse roles with new logs. Repeat roof-to-roof and from each indoor
placement to its roof. Use the actual handheld when it supports the USB
commands. A P1 indoors only measures a proxy. For background conditions
record at least 24 hours with --seconds 86400 and omit --send. The recorder
then injects no probes. Normal repeater traffic may continue. Five-second
meter samples may repeat a smoothed noise value or lack it entirely.
This is neither a spectrum survey nor a direct interference measurement.

Only zero-hop probes with matching random IDs count. A missed probe requires
a continuous receiver meter window with increasing uptime and no new queue
drops. Unknown means no eligible trials. The denominator counts accepted
queue submissions. Confirm actual transmissions separately before interpreting
loss as propagation loss. Keep raw logs private.
