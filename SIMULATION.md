# Offline mesh simulation

Run from the repository root with stable Rust and Python 3.9+. The simulator is
compiled only for host tests. It has no physical radio interface. Cargo needs
the locked dependencies available on the first build.

```sh
cargo test --locked -p mcrs-repeater --lib repeater::sim
python3 tools/sim.py faults --radio capture
python3 tools/sim.py peak --seed 3 --spread-ms 1900 > peak.json
python3 tools/sim.py year
python3 tools/sim.py --help
```

Ordinary tests cover recovery after truncated input, invalid driver lengths,
reordering, replay, overload, collisions, partitions and power loss. The
ignored report test is a command-line entry point invoked by the Python tool.
For repeatable comparisons keep the code, build settings, seed and graph fixed.
Vary seeds before drawing conclusions.

## Presets

| Command argument | Virtual network | Question |
| --- | --- | --- |
| line | Five in a chain | Can a quiet flood traverse four links? |
| faults | Five in a chain, 10% truncation and 20% duplicate reads of intact frames | How much traffic survives synthetic receive faults? |
| grid | 16 by 16, source 0 to target 4 | How does a short route perform in a large network? |
| peak | 8 by 8, six probes every two seconds | How does burst timing affect congestion? |
| outage | Six in a chain, split for the middle third, resets every 170 seconds | When does fresh traffic resume? |
| solar | Four in a chain, 1% initial charge, three days | Do nodes return after solar charging? |
| year | Four in a chain, hourly probe, weekly random reset, 1% loss | Does forwarding continue over a simulated year? |

## Custom links

By default only horizontal and vertical neighbors hear one another. For a line
set width equal to node count. A file of undirected pairs of zero-based IDs
replaces the grid. This example models six homes in a ring, each sending one
probe per minute to the opposite home.

```sh
printf '0 1\n1 2\n2 3\n3 4\n4 5\n5 0\n' > ring.txt
python3 tools/sim.py line --edges ring.txt --nodes 6 --width 6 \
  --source 0 --target 3 --burst 6 --spread-ms 45000 --text-bytes 48 \
  --interval 60 --seconds 1800 --loss 20 --ppm 30 --seed 0
```

The first probe uses the specified endpoints. Successive probes within each
batch advance both IDs by one modulo the node count. The first and last sends
span the spread window. Loss, damage and duplicate rates use parts per thousand.
Damage truncates received data to one byte inside the virtual driver.
Duplicate reads happen locally. These are bounded regression scenarios.
They do not establish resistance to arbitrary hostile traffic.

## Interpreting JSON

- Each node runs the MCRS radio task, packet handler, periodic adverts and
  battery sampling on a virtual clock. Simulated reboots preserve in-memory
  flash and discard volatile queues. No MCU watchdog or real flash is exercised.
- Each scheduled probe counts toward sent, even during an outage. Delivery
  counts the first intact reception at the target before the simulation ends.
  Latencies cover delivered probes only. after_heal_ms measures time from
  reconnection to the first arrival of a probe sent after reconnection,
  including the wait for the next scheduled send.
- Default probes are flood ACKs. The text option uses group packet framing
  with opaque synthetic bytes and a dummy MAC. It measures forwarding cost.
  Application decryption, phone delivery and client retries are outside the model.
- Reception counters count individual receivers, including background traffic.
  A single broadcast can produce many collisions. The channel uses packet
  airtime and half-duplex radios. The default strict mode drops overlapping frames. Experimental capture
  mode models signal levels and synchronization. Neither models terrain.
- Energy estimates assume 48 Wh capacity, 50 mW idle, another 350 mW during
  transmission, zero drain while off, and fixed solar input from 10 to 14
  local hours. Empty batteries restart at 10%. Calibrate before using these
  estimates for sizing. No preset predicts field reliability.

## Receiver models

Keep `--radio strict` (default) for the original regression results. Add
`--radio capture` to use the experimental receiver. The simulator changes
reception during the run, so a rescued packet can itself cause more forwards.
The firmware and transmitted format are unchanged.

The graph accepts two optional signal levels per line in capture mode.
For example, `0 1 -89 -92` means a mean of −89 dBm at node 1 from node 0
and −92 dBm in reverse. One level applies both ways. Use one row per pair.
Include weak interfering paths as well as reliable ones. Missing edges imply
complete isolation. Use measured levels where possible and avoid adding
synthetic variation twice.

```sh
python3 tools/sim.py line --edges ring.txt --nodes 6 --width 6 --target 3 \
  --burst 6 --spread-ms 45000 --text-bytes 48 --interval 60 --seconds 1800 \
  --loss 20 --ppm 30 --seed 0 --radio capture --defer 4 5
python3 tools/sim.py peak --radio capture --hold-db 3 --spread-ms 1900
```

### Receiver assumptions

Each receiver has one demodulator. Received powers of competing frames
are summed in linear units. Even failed packets continue to interfere.
A candidate needs six contiguous usable symbol durations within the programmed
preamble and sufficient signal through synchronization. A stronger packet
can displace it during synchronization. Afterward the radio remains occupied
until the frame ends, even when its payload fails. A second packet with
enough remaining preamble can still be acquired. Airtime comes from the
firmware radio profile. Event boundaries are quantized to milliseconds.

| Option | Default | Effect |
| --- | ---: | --- |
| `--shadow-db` | 4 | Standard deviation in dB of reciprocal static link variation around −92 dBm for links without explicit levels |
| `--fade-db` | 2 | Independent per-packet, per-direction standard deviation in dB |
| `--noise-dbm` | −115 | Receiver noise floor, with a separate sensitivity gate of −10 dB SNR at SF8, adjusted by −2.5 dB per additional spreading factor |
| `--acquire-db` | 6 | Required signal to aggregate interference ratio during acquisition |
| `--hold-db` | 1 | Required ratio in dB after synchronization |
| `--fec-symbols` | 0 | Set to 1 to tolerate one impaired symbol per payload block of coding-rate denominator length. The first eight symbols after synchronization get no allowance |
| `--osc-ppm` | 0 | Uniform oscillator offset bound per node. Relative error above a quarter bandwidth fails reception. Independent of clock drift from `--ppm` |

The two dB variations are Gaussian. Set both to zero for deterministic
link levels. The separate `--loss` gate still applies after decoding. Use
`--loss 0` to isolate receiver behavior. The RF counters precede random
loss, damage and duplicate injection. The received SNR reported to the
firmware uses the noise floor only. Carrier sensing uses a sensitivity
threshold. No actual chirps, decoder, real oscillator tracking, adjacent
channels or multipath are simulated. The erasure option approximates error
correction. It cannot reproduce bit-level decoder behavior.

Use `--trace` for short examples. Match `receptions` to transmissions by
sender and end time. Reception rows include background packets. `rf.captured`
counts successfully decoded receptions with any overlap. `rf.corrected`
can be a subset. Failures distinguish weak signal, oscillator offset, missed
synchronization, data loss and half-duplex conflict. Resets and partitions
can remove in-flight receptions before accounting.

The timing distinction was informed by [Haxhibeqiri et al.](https://doi.org/10.3390/s17061193)
and [Pham and Ehsan](https://pmc.ncbi.nlm.nih.gov/articles/PMC7865706/).
The thresholds are modeling assumptions or approximations.
There is no calibration against Solar P1 hardware.

### Sensitivity check

For the command above, pool seeds 0–9 with and without `--defer 4 5`.
Each column covers 1,800 radio probes. All other capture settings use
the defaults. These are sensitivity runs on one layout.

| Model | Ordinary timing | Deferred relays 4 and 5 |
| --- | ---: | ---: |
| Strict | 142 | 1,789 |
| Capture, 0 dB hold | 870 | 1,794 |
| Capture, 1 dB hold | 790 | 1,790 |
| Capture, 3 dB hold | 593 | 1,789 |
| Capture, 6 dB hold | 388 | 1,787 |

With perfectly equal levels and no variation, moving the hold requirement
from 0 to 1 dB changes ordinary delivery from 84.0% to 7.9%. Equal-power
results are unusually sensitive to threshold choice. Compare several
settings and layouts before drawing a deployment inference.

## Congestion experiments

Use `--policy off|guard|stock|adaptive` and optionally `--secondary 13 14` to
assign specific relays the redundant mode. Use `--schedule burst|slots|random`
to choose source timing. See [CONGESTION.md](CONGESTION.md) for paired runs.

## Stock MeshCore smoke test

On Linux with a C++17 compiler and a local MeshCore checkout, run
`tools/check-stock.sh /path/to/MeshCore`. Tested with repeater-v1.19.0.
Stock C++ serializes an ACK and opaque group text for each of the three
path-hash widths. Adaptive and redundant MCRS repeaters relay them. Stock C++
parses, routes, appends a hop and rejects a repeat with a one-entry seen table.
The adapter uses a fixed relay policy and simulated hardware. Stock firmware
scheduling and cryptography are outside this check. All general scenarios
use MCRS nodes.

## Timing experiments

Use the ring file above. Run once with the defaults and again with
`--defer 4 5`, which enables `flood.defer` on nodes 4 and 5. Use `--trace` on
short runs to include the probe ID, sender and transmission start and end times
in milliseconds. These events record transmission attempts, including ones
that collide. They exclude background adverts.

```sh
python3 tools/sim.py line --edges ring.txt --nodes 6 --width 6 --target 3 \
  --seconds 10 --text-bytes 48 --trace
python3 tools/sim.py peak --spread-ms 1900 --relays 0 1 2 3 4 5 6
```

In the first command, nodes 4 and 2 both reach node 3. They transmit during
1511–2086 ms and 1739–2314 ms at seed 42. The 347 ms overlap loses both
copies in this channel model. With deferral on nodes 4 and 5, node 3 receives
the first copy at 2314 ms. A separate regression test disables node 1 and
checks that the delayed path can still deliver.

The second command limits forwarding to the listed IDs. Other nodes can still
originate and receive traffic. This selection serves the preset's six fixed
source and target pairs. It leaves much of the grid without relay coverage.

### Sample results

Each strict-mode row pools seeds 0–9 for the six-home example, 48-byte synthetic bodies,
2% loss, 30 ppm drift bound and 1,800 total probes. With six sends in a batch,
the gap is one fifth of `--spread-ms`. The next batch starts after 60 seconds.

| Gap within batch | Default | Defer 4 and 5 |
| --- | ---: | ---: |
| 0 ms | 6 | 12 |
| 1,000 ms | 881 | 996 |
| 1,500 ms | 1,306 | 1,381 |
| 2,500 ms | 305 | 1,337 |
| 4,000 ms | 145 | 1,727 |
| 9,000 ms | 142 | 1,789 |

At 9,000 ms with loss and drift disabled, the counts were 0 and 1,800.
Deferring every relay yielded 0. The symmetry matters. Seeds vary loss,
clock drift and random backoff. Node identities and the packet sequence stay
fixed, so the deterministic forwarding jitter repeats across seeds.

Do not extrapolate this role assignment to other graphs. The peak grid at
380 ms spacing delivered 2,395 of 18,000 probes with defaults and 1,663 with
nodes 4 and 5 deferred. Longer queues and a busy channel can erase the intended
spacing. Test each layout before deploying.

## Receiver sensitivity experiments

See [RINGS.md](RINGS.md) for paired stock comparisons. The following options
are opt-in. The report includes counts offered and received by destination ID.

```sh
python3 tools/sim.py line --radio capture --schedule random --window-ms 3000 \
  --lengths 16 32 48 64 96 128 --policy stock --sense-symbols 3 --rx-guard \
  --scan-ms 5 --late-lock --slow-db 3 --background 20 --sim-hops 8
```

* `--window-ms` limits independent random submissions within each interval.
  `--lengths` samples group body sizes uniformly from the supplied list.
  `--sim-hops` overrides unscoped hop limits in virtual devices only.
* `--sense-symbols` delays sensing. With a positive delay, out-of-offset
  signals still interfere but do not assert busy. `--late-lock` allows
  reception after returning to RX if six whole usable preamble symbols remain.
* `--rx-guard` distinguishes a locked packet from a busy channel, waking at
  packet completion. `--scan-ms` temporarily disables MCRS reception during
  the simulated channel check and samples busy at both ends. This is a
  sensitivity parameter. Actual CAD and IRQ timing depend on the radio.
* `--slow-db` sets the standard deviation of a reciprocal Gaussian fade
  shared for 30 seconds. `--background` sets the probability in thousandths
  of a shared −95 dBm interferer in each independent 250 ms slot.
