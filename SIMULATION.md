# Offline mesh simulation

Run from the repository root with stable Rust and Python 3.9+. The simulator is
compiled only for host tests. It has no physical radio interface. Cargo needs
the locked dependencies available on the first build.

```sh
cargo test --locked -p mcrs-repeater --lib repeater::sim
python3 tools/sim.py faults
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
  airtime and half-duplex radios. Overlaps at a receiver lose both frames.
  This can penalize equal-length parallel routes. There is no signal capture,
  terrain, link budget or measured interference model.
- Energy estimates assume 48 Wh capacity, 50 mW idle, another 350 mW during
  transmission, zero drain while off, and fixed solar input from 10 to 14
  local hours. Empty batteries restart at 10%. Calibrate before using these
  estimates for sizing. No preset predicts field reliability.

## Stock MeshCore smoke test

On Linux with a C++17 compiler and a local MeshCore checkout, run
`tools/check-stock.sh /path/to/MeshCore`. Tested with repeater-v1.19.0.
Stock C++ serializes a fixed ACK. Two MCRS repeaters relay it. Stock C++
parses, routes, appends a hop and rejects a repeat with a one-entry seen table.
The adapter uses a fixed relay policy and simulated hardware. Stock firmware
scheduling and cryptography are outside this check. All general scenarios
use MCRS nodes.
