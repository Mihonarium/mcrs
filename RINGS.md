# Repeater scheduling and ring experiments

For an unmeasured site, keep the original setting until you have a baseline.
Test `set congestion stock` before trying cancellation or manually delayed relays.
Keep the existing radio profile and test each direction. To undo a timing trial,
restore both the previous congestion mode and the previous `flood.defer` value.
No client changes are required.

## What changed

MCRS now offers the default timing rules of [MeshCore repeater v1.19.0](https://github.com/meshcore-dev/MeshCore/tree/repeater-v1.19.0)
as a local scheduling option. For packet airtime T in milliseconds it draws a
uniform integer from zero through 5 × floor(0.5 T) for flood forwards and
5 × floor(0.3 T) for direct forwards. Ready group and advert floods with
shorter paths go first after normal traffic. Retry after 120, 240 or 360 ms
on a busy channel or an active reception. The delay applies to the whole
queue. A pending interrupt is serviced immediately. Recheck the radio before
transmission rather than forcing a send through active reception.

The option retains MCRS packet parsing, queue reserve, discovery controls,
airtime limits, retry bounds, duplicate handling, configured hop limits and
explicit extra delays. It does not implement all stock scheduling semantics.
For example, stock uses a shared pool of 32 packets and can eventually force
transmission after extended channel activity. The test MCRS profile has 16
outbound entries. Delays are based on MCRS encoded lengths. Other than stock
mode, the existing forwarding modes are unchanged. The default remains off.

## What the comparisons mean

Each house has a source, a destination and a repeater. Source i addresses
the destination floor(N/2) houses around the ring, except in the near test.
Each submission is a group flood. Success is first radio delivery to that
designated destination. The percentage does not measure receipt by every
member, application decryption, direct messages, ACKs or retry success.
A full round makes N submissions. With fixed rounds per minute, increasing
N increases total traffic as well as route length.

* **cpp** runs the stock C++ Mesh, Dispatcher, StaticPoolPacketManager,
  SimpleMeshTables and Packet code on the relays. The host adapter supplies
  the simple repeater's default flood timing, simulated radio and clock,
  seeded randomness, OpenSSL SHA-256 and permissive forwarding for these
  synthetic one-byte-path unscoped floods. It omits region policy, device
  drivers, loop policy, keys and application handlers. The stock loop polls
  every millisecond while queued. All endpoints run the MCRS host model.
* **off**, **guard**, **adaptive** and **stock** are MCRS settings. The stock
  setting is distinct from the C++ reference. Non-relay endpoints use the
  selected base policy, off for cpp. This matters if the source senses a busy
  channel. Background adverts and periodic tasks are disabled on both sides.
* **pair** delays the last two neighboring relays by two airtimes in guard
  mode. **alternating** delays odd positions. **stockpair** delays the last
  two in stock mode. **secondary** enables redundant mode on odd positions
  and stock elsewhere. **rotate** uses guard with the delayed pair starting
  at seed modulo N. **mixedpair** uses those two guard relays among C++ peers.
* **ab-** means that the named components were removed from the new stock
  setting in a temporary test build. Delay reverts to adaptive group timing,
  priority to the bounded guard priority, backoff to ordinary MCRS channel
  handling, and rx removes only the new active-reception randomization.

## Findings

1. **Check reachability first.** The default unscoped cap is five. A ten-house
   ring needs six relay transmissions to reach the opposite endpoint. It
   delivered zero with MCRS defaults in this test. The other suites allow
   16 MCRS forwards, sufficient for the tested paths. This is an experiment,
   not a recommendation to extend the reach of public floods.
2. **Equal-length paths matter.** On regular even rings both copies can
   reach the last relay together. At six houses with random submissions,
   delaying two adjacent relays raised guard delivery from 53.7% to 87.3%.
   At five houses it fell from 89.4% to 74.4%. On a ring with shortcuts or a
   broken link the best roles can change. Check the worst house as well.
3. **Active reception changes the result.** At six simultaneous check-ins
   every minute, 40 seeds × 30 rounds, a 5 ms scan and modeled RX lock,
   cpp delivered 35.1%, adaptive 23.9%, stock without the new RX delay 24.9%,
   and stock with the delay 33.3%. Removing the delay lets multiple relays
   try as soon as the same frame ends. With immediate busy sensing alone
   this synchronized retry was invisible. The effect is conditional on
   the model and needs an over-the-air test.
4. **Spread check-ins.** In the guarded irregular layouts, cpp averaged
   56.2% for synchronized submissions, 56.0% over three seconds, 76.4% over
   15 seconds, 90.2% over a minute and 97.2% in evenly spaced slots. These
   are equal-weight means across six sizes and 12 seeds per size. Slotting is
   a human or source-side convention for routine check-ins. It assumes a
   shared clock and does not delay urgent traffic in the firmware.

## Reproduce

Linux requires a local checkout of MeshCore at repeater-v1.19.0, C++17,
OpenSSL development headers, Python 3 and the Rust toolchain for MCRS.
From the repository root, choose a new output directory.

```sh
bash tools/rings/compare.sh /path/to/MeshCore cause cpp stock adaptive --seeds 2 --rx-guard --scan-ms 5 --hops 16 > quick.csv
bash tools/rings/compare.sh /path/to/MeshCore matrix /tmp/mesh-results
```

The host compiler works in a temporary copy and a private Cargo target
directory. The only Rust FFI for this experiment is in a host template.
It is absent from normal tests and firmware. The adapter accepts only the
runner's synthetic fixtures. Each trial runs in a new process.

The reference preset uses SF7, 62.5 kHz, CR 4/5, 2% independent loss,
30 ppm clock drift, 48-byte bodies and 30 seconds to drain. See
[SIMULATION.md](SIMULATION.md) for capture assumptions.

| Suite | Conditions |
| --- | --- |
| default, size | 4, 5, 6, 7, 8, 10, 12, 16 houses. Default hop limits vs sufficient reach |
| shape | 6 and 10 houses. Nearby target, shortcut, gap, second neighbors or two access relays per endpoint |
| load | One submission per house every ten seconds |
| real | Vary body length, weak links, direction, interference-only cross-links, sensing delay, fading, offset, capture, FEC and loss. Jitter spreads the burst evenly over three seconds |
| cause | Six houses, change individual scheduler components and combinations |
| rx0, rx5, rx12 | Six houses, respect active reception, vary MCRS scan duration in milliseconds |
| field, guarded, extra | Synthetic regular and irregular neighborhoods, with mixed lengths. Guarded and extra include RX lock and 5 ms scans. Extra supplies more policies for guarded |

The irregular model perturbs ring coordinates by up to 0.23 nominal spacings
per axis and puts endpoints within 0.12 per axis of their site. Mean signal
is −111 − 32 log10(distance) dBm with distance floored at 0.1, 10 dB loss
per indoor endpoint, 5 dB Gaussian obstruction and 2 dB directional imbalance.
Links below −133 dBm in both directions are omitted. The geometry can add
shortcuts and direct endpoint reception. This is a sensitivity test with
invented parameters, not a Berkeley propagation estimate. Both field layouts
use 3-symbol sensing, late acquisition, 3 dB slow variation, 3 dB packet
variation, 5 ppm oscillator spread and 2% background slot occupancy.
Irregular layouts vary with seed. Device identities remain fixed. Seeds pair
network inputs, but changing transmission order changes later random draws.

The summary reports delivery, median seed p95 among delivered packets, summed
transmitter time per submission, and the mean of each seed's worst destination
rate. Latency starts when submitted, excluding any wait for a check-in slot.
Paired standard errors cover seed variation only. Never infer geographic
coverage from these values. Validate with separate TX/RX logs at every site,
including a busy hour and one relay offline, before enabling suppression.
