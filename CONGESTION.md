# Congestion control

This is an opt-in MCRS repeater setting. Neighbors can run stock MeshCore.
Keep the existing radio preset, paths, packet formats, ACKs and keys.
There is no new coordination traffic. Changed scheduling can still change
which packets arrive, especially under load.

See [ring experiments](RINGS.md) for the stock comparison and hardware timing assumptions.

## Rollout

Record a baseline with `get congestion` showing `off`. Try `set congestion guard`
on one relay. Check `get congestion.stats` for the counts of cancelled forwards
(suppressed), low-priority packets refused to protect queue space (reserved)
and discovery requests limited. Measure delivery in both directions at every
house, especially during simultaneous check-ins and with a relay offline.
Compare tail latency and airtime as well. Use `set congestion off` or
`unset congestion` to restore the default. Change one setting at a time.

* **guard** retains the original flood delay. It spreads startup and periodic
  adverts by up to 15 seconds, remembers successful local floods to avoid
  forwarding their echoes, and limits discovery replies to four admissions
  per rolling 120 seconds with a randomized delay. In queues larger than one,
  group floods and adverts leave the last slot free. Other ready traffic,
  including direct packets and ACKs, can pass a waiting flood for up to two
  seconds after it becomes eligible. This cannot preempt an active transmission.
* **stock** uses stock-style forwarding windows, shorter-path priority for group and advert floods, and queue-wide randomized busy-channel retries. It retains MCRS limits and the guard protections.
* **adaptive** adds a randomized forwarding delay for group text, group data
  and advert floods. At tier zero the window is 2.5 packet times, bounded
  to 120–5000 ms. As recent RX/TX activity, busy channel checks and queue
  depth rise, the delay moves back toward the original schedule.
* **redundant** is for a secondary relay with verified overlapping coverage.
  It uses the wide window plus one packet time (extra wait capped at 2500 ms).
  It cancels a queued group or advert flood after matching copies arrive
  one hop deeper with two distinct previous-hop hashes of the same width.
  This does not cancel direct messages or ACKs. Existing `flood.defer` takes
  precedence for delay, but does not disable cancellation.

Hearing two other forwarders says nothing about whether the destination can
hear either. Path hashes can collide and are unauthenticated. Never rely on
suppression at a bridge, a coverage boundary, or where misleading copies are
a concern. Discovery limits can delay legitimate discovery. No mode prevents
jamming or makes a saturated channel reliable.

## Paired experiments

Run `python3 tools/congestion/bench.py > runs.csv` from the repository root.
For a quick check add `--layout dense --seeds 1`. See [the simulator](SIMULATION.md)
for prerequisites and model limits. Seeds 10–19 vary loss, drift and timing
on fixed layouts. The capture model uses SF7, 62.5 kHz, CR 4/5, 2% link loss,
up to 30 ppm drift, 48-byte synthetic group bodies and a 30-second drain.
Six sources submit once per stated interval, except the single-source chain.
Slots and bursts describe source submissions only. The redundant column uses
adaptive on the other nodes. Off is baseline MCRS. All values are simulated
percentages of submitted probes reaching their designated destination.

| Layout and interval | Off | Guard | Adaptive | Redundant |
|---|---:|---:|---:|---:|
| Six homes, random 60 s | 49.56 | 50.11 | 65.00 | — |
| Six homes, simultaneous 60 s | 27.17 | 28.44 | 30.72 | — |
| Six homes, evenly spaced 60 s | 53.67 | 53.33 | 70.33 | — |
| Six homes, random 60 s, relays 16 and 17 deferred | 85.94 | 86.44 | 83.00 | — |
| Ten mutually audible relays, random 60 s | 86.44 | 86.00 | 85.78 | 92.06 |
| Same, random 10 s | 49.47 | 48.58 | 49.14 | 65.06 |
| Same, random 2 s | 12.64 | 12.71 | 12.38 | 20.74 |
| 8×8 grid, evenly spaced 10 s | 64.19 | 58.89 | 55.31 | 55.69 |
| Five-link chain, random 60 s | 90.67 | 89.67 | 88.67 | — |

In the dense 10-second case, designating relays 13–21 as secondary reduced
summed transmit time across all boards (including background traffic) from
1282 to 881 ms per submission. Median per-seed p95 for delivered probes fell
from 3086 to 2322 ms. Summed radio time counts overlapping transmissions
separately. On the grid at 10-second slots there were zero cancellations and
all enabled modes lost delivery. The model is uncalibrated. These numbers
cannot predict a particular neighborhood or a mixed-firmware network.

## Design references

[RFC 5148](https://www.rfc-editor.org/rfc/rfc5148.html) discusses jitter for
periodic, reactive and forwarded traffic. [Trickle](https://www.rfc-editor.org/rfc/rfc6206.html)
and [Tseng et al.](https://static.aminer.org/pdf/PDF/001/082/394/adaptive_approaches_to_relieving_broadcast_storms_in_a_wireless_multihop.pdf)
motivate listening before retransmission and counting redundant receptions.
The thresholds here are experimental. This does not implement Trickle.

## Additional timing experiments

Use one of the following modes on a test relay. Each includes stock-style
scheduling and adds 15 seconds to automatic advert jitter when busy or
queued. Inspect `get congestion.timing` for delay counters. Restore with
`set congestion off`. No wire-format changes are required.

* `set congestion wide` doubles the randomized group flood window from
  about 2.5 to 5 packet times.
* `set congestion surge` widens it only when recent activity exceeds
  one packet time plus 100 ms.
* `set congestion learn` also shifts predicted overlaps by up to one packet
  time (at most 2.5 seconds) using a bounded history of overheard forwards.
  Short path hashes can collide. Timing hints never authorize dropping traffic.

The nRF52840 build now uses a 24-entry TX queue and 72 KiB heap in all modes.
See [coverage experiments and companion usage](COVERAGE.md) for tradeoffs
and a way to measure whether neighboring relays cover different homes.

## Optional busy-channel and overlap experiments

Use `set congestion patient` for up to 64 busy checks with randomized delays
around a quarter to three quarters of packet airtime, subject to the minimum
backoff. Existing packet expiry and airtime limits still apply. This changes
retry scheduling. It does not shorten an individual SX1262 scan.

`set congestion neighbor` also learns local forwarding overlap. Under load it
can delay eligible multi-hop group text and cancel queued copies after two
distinct witnesses. Demand includes transmitted and canceled airtime in six
10-second bins. Enter at 4.8 seconds and exit below 3 seconds. Witnesses
are path hints, never proof of delivery. A close neighbor can have a different
view of a remote house. Keep this mode experimental. Either mode replaces
the previous congestion mode. Restore with `set congestion off`.
