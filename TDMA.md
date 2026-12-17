# Distributed TDMA for MeshCore rooftops

Experimental, opt-in, single-frequency scheduling for small groups. Use the
existing [rooftop setup](ROOFTOP.md) for software dependencies and radio
configuration. Each participating house runs one Linux process connected by
USB to an MCRS relay built from this branch. Other MeshCore users keep their
normal firmware, app and radio settings. They can send at any time.

We chose soft TDMA because cooperating houses can take turns while the
receiver stays on the existing MeshCore channel. There is no frequency
hopping, new PHY, network time service, mandatory membership or scheduler
in the stock phone app. This is a custom application protocol. These turns
schedule submissions. Carrier sensing, queuing, duty limits and competing
traffic still affect actual transmissions. This cannot isolate a network.

## Trial

Use an unscoped private stock group with its 16-byte key in channel.hex.
Generate a second independent secret once in a private directory.

```sh
umask 077
openssl rand -hex 32 > coordination.hex
```

Provision both keys privately to each participating host. Use separate state
and schedule paths per site. Keep state across restarts and never clone it.
Launching this process begins radio transmissions even with no keyboard input.

```sh
python tools/coverage/coordinate.py /dev/ttyACM1 --name Alice \
  --key channel.hex --coord-key coordination.hex \
  --state site.json --schedule turn.json
```

Use `/status` to compare roots and slots. Wait for distinct non-null turns
before testing `/send Checking in`. A normal submission can wait one 160 s
cycle on a stable network. Only one regular submission can be pending.
`/urgent Need help` bypasses the turn. Queued means accepted by the radio.
The host continues listening on stdin EOF. Use `/quit` to stop. The optional
`--echo-guard` has the same limitations as in ROOFTOP.md.

A second, ordinary USB companion on **the same Linux host** can use the turn
without knowing the coordination secret. Choose one sender per house per turn.
The second command below transmits. checkin.py supports the same option.

```sh
echo 'Checking in' | python tools/coverage/channel.py 0 --short --schedule turn.json
echo 'Checking in' | python tools/coverage/channel.py 0 --short --schedule turn.json --send /dev/ttyACM0
```

Stop the service before using the relay console. `roof off` or reboot clears
the volatile settings. The hold expires after 90 s without refresh. Schedule
readers reject snapshots older than 45 s or from another boot. Lost sync,
missing snapshot or no free slot falls back to ordinary sending with 0–3 s
jitter. On USB loss restart the process once reconnected. Budget backup
power for the computer. The radio alone cannot run the scheduler.

## How it works

1. Neighbors exchange zero-hop Direct GroupData with developer type 0xffff.
   The 61-byte payload is a 45-byte versioned record and 16-byte HMAC-SHA256
   tag in addition to stock channel encryption and MAC. See tdma.py for
   little-endian fields and key derivation. Each host retains sequence
   high-water marks for up to 128 IDs. New IDs beyond that are ignored.
   Shared-key holders can impersonate each other. Losing the state loses
   replay history. Beacons alone cannot set a follower's phase.
2. The lowest reachable ID is the clock reference. A follower challenges
   a parent up to eight hops deep with a random 64-bit nonce. It estimates
   the clock offset from the midpoint of a round trip excluding reported
   processing time. It requires two estimates within 90 ms, a 100–850 ms
   corrected round trip and limits changes to 150 ms while locked.
   Equal-length packets reduce airtime asymmetry. Software timestamps
   still include queueing and USB delays. Only scheduler phase changes.
   Stock text timestamps still use the host wall clock.
3. A valid estimate lasts seven minutes. Neighbors expire after nine.
   Partitions can temporarily disagree. A stable follower retries sync
   every 120–165 s or 210–255 s with at least ten neighbors. Four out-of-bounds
   replies since the last lock or parent change trigger a 60–105 s retry interval. Control and
   repair submissions share a cap of six per minute per host.
4. A site starts at ID modulo 32. A lower ID wins a collision. Neighbor
   bitmaps guide random reselection, and common neighbors can flag hidden
   conflicts. Local reuse is allowed. A turn starts 150 ms into a 5 s slot.
   No guarantee of convergence in a changing graph.
5. Every 30 s the host samples the relay queue and changes in TX and RX
   airtime. Two consecutive votes choose 750 ms for a queue of four or
   65% combined radio load, 1250 ms for repeated local demand or missing
   messages with spare capacity, otherwise 1000 ms. Only forwards pause.
   Local traffic, timing replies and repairs can still interrupt reception.
6. Each hello advertises one keyed digest of recent group text. A host
   missing it can ask the advertiser up to twice in 90 s. Other requesters
   defer on overhearing the request. The reply carries the original encrypted
   group text with a zero-hop Direct header. The coordinator only displays
   a solicited matching repair. Repaired copies are never advertised again.
   The cache holds 96 entries for ten minutes. Repairs are best effort,
   limited to nearby radios and unscoped chat up to 64 encrypted bytes.
   Stock clients may see a local copy. Stock group text provides no proof
   of author identity. There are no universal receipts.

## Reproduction

Set MC to an upstream MeshCore repeater-v1.19.0 checkout. With the Python
environment active, run the following host-only checks.

```sh
python -m unittest discover -s tools/coverage
bash tools/coverage/stock-frame.sh "$MC"
bash tools/rings/compare.sh "$MC" local
bash tools/rings/compare.sh "$MC" endurance > endurance.jsonl
python tools/coverage/endurance.py --stress > stress.jsonl
```

The upstream Utils.cpp test uses OpenSSL primitives. A separate host build
of the upstream Mesh and Dispatcher with a synthetic radio and no channel
keys forwards ordinary group floods and keeps both direct forms local.
These checks do not exercise a physical modem, BLE or the phone UI.

## Interpreting the simulations

The Python test runs the actual coordinator state machines with a simulated
radio. Three seeds per graph, independent clock offsets and ±40 ppm drift,
10% independent packet loss, 260 ms occupancy, overlapping receptions lost,
5–35 ms additional delay, two-second polling with immediate receive callbacks.
A 24 h split begins at hour 24. The lowest-ID node goes offline at hour 56,
then returns at hour 64 with retained counters and a 52.123 s phase jump.
Every 30 s a usable site must have a turn, the correct component root,
phase within 100 ms and no direct slot conflict. The five periods in each
row follow those four transitions. Initial IDs use distinct slots. Collision
handling is covered by separate unit tests.

One synthetic flood every five minutes reaches each online member of the
sender's component independently with 85% probability. Only control and repair
use the radio model. This deliberately isolates recovery of scattered losses.
It excludes unreachable homes, correlated failures of the initial flood,
and airtime competition with the original traffic. The airtime column sums
260 ms per protocol transmission divided by elapsed time, including spatial
reuse. It is an overhead estimate. No field delivery probability or net gain
over stock follows from these results.

| Houses and links | Usable site samples | Missed recipients repaired | Incomplete messages before → after | Aggregate airtime |
| --- | ---: | ---: | ---: | ---: |
| 8 fully connected | 99.49% | 2,084 / 2,085 | 1,459 → 1 | 4.33% |
| 8 in two clusters with one bridge | 99.46% | 2,055 / 2,085 | 1,459 → 21 | 4.28% |
| 16 fully connected | 98.62% | 4,681 / 4,682 | 2,136 → 1 | 8.40% |

Each row includes 2,592 synthetic messages across three runs. Before
lengthening steady-state sync intervals in dense networks, the 16-site
case had 93.95% usable samples and 11.28% aggregate airtime.

The stress suite compresses the same events into six hours on the bridged
graph. Increasing the upper bound on additional receive delay from 35 ms
to 200 ms to 500 ms reduces usable samples from 93.52% to 91.14% to 29.54%.
At 500 ms, backing off on repeated out-of-bounds replies reduced protocol
airtime from 8.71% to 6.48% at the cost of lower schedule availability
(46.98% before backoff). These delays are sensitivity assumptions. Measure
on real hardware before relying on timing.

The separate Rust experiment uses six relays in a line, one seed, 144
messages in 72 h, a modeled 48 Wh battery, 50 mW idle and 350 mW extra
during TX. Full charge delivered 130 messages, also 130 with periodic
reboots and 85 with a day-long partition. Starting at 1% delivered 18 in
darkness or 125 with 1.8 W from 10–14 h daily. All six solar nodes came
back after about 3.07 h offline at 10% charge. This model excludes the USB
computer and the Python coordination traffic. It does not measure P1-Pro
battery life. Adaptive widths have unit coverage only.

For a field trial, log TX start and RX completion at the radio, compare
the same check-ins with scheduling disabled and enabled, and measure
all-house delivery by deadline, worst-house loss and airtime. Keep ordinary
unscheduled messaging available throughout.
