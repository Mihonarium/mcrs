# House graph trials

These are controlled simulations. No physical devices were tested. The spatial
graphs use synthetic locations and path loss, with no Berkeley terrain survey.

## Reproduce

Use the Python environment and MeshCore repeater-v1.19.0 checkout in
[TDMA.md](TDMA.md). Set MC to the upstream checkout directory.

```sh
bash tools/rings/compare.sh "$MC" houses > matrix.csv
bash tools/rings/compare.sh "$MC" houses --stress > stress.csv
bash tools/rings/compare.sh "$MC" houses --spatial > spatial.csv
bash tools/rings/compare.sh "$MC" houses --hops > hops.csv
python tools/coverage/house_sync.py > sync.jsonl
python -m unittest discover -s tools/coverage
```

## Flood tests

Each house has one simulated non-forwarding client and one roof. Each client
submits one 48-byte encrypted-body group frame. The receiver metric is first
radio arrival at another client. No phone delivery, ACK, repair or retry is
assumed. TX counts include clients and forwards. We use the Bay profile, 2%
loss parameter, 30 ppm clock setting, background interference probability
0.02 per 250 ms slot, capture, fading and half duplex. The C++ fixture uses
upstream Mesh and Dispatcher with synthetic radio, tables and timing hooks.
All clients use the same simulator. This compares relay implementations,
not complete retail firmware images. All relays have a 16-hop unscoped cap
unless specified. Earlier harnesses may ignore alternating stock or the
stock hop limit. Use the rebuild commands above.

* cpp uses the upstream C++ fixture. off uses MCRS with congestion policy
  disabled. wide uses MCRS wide. mixed assigns stock to odd relay IDs and
  wide to the rest. guarded adds a 1 s forwarding hold every 5 s and an
  echo guard to wide. long uses wide with a 48-hop cap.
* access submits one check-in every five seconds starting at 100 ms. random
  draws uniformly from the same total interval. rush draws from a 10 s
  window. quiet uses 30 s spacing. These are imposed schedules without
  coordination traffic. Neither the queue deadline nor all30 includes
  waiting for a turn. The simulator drains for 30 s after the traffic window.
* The first eight layouts have only local client-roof links at −84 dBm and
  the specified roof links at −104 dBm. IDs are shuffled per seed. twin
  and double connect two complete subgraphs via one or two disjoint edges.
  The others are chain, ring, star, partial square grid, binary tree and
  complete graph. flats and hills are shorthand for spatial draws from the
  same 5.45 × 5 km rectangle. The respective 2.5 km and 1.3 km reference
  distances give mean −122.5 dBm before shadowing, directional variation
  and 10 dB attenuation per indoor endpoint. Direct client paths are possible.
* Each CSV row covers one graph, size, seed, pace and firmware. For n houses
  divide hits by n(n−1), and all, all30 and none by n. all30 requires all
  other clients within 30 s of submission. worst is the fewest distinct
  senders received by any client. ms sums transmitter airtime across devices.
  Pool counts before dividing. Seeds 17, 83 and 111 are paired across
  configurations. spatial adds 401–412 at 8, 16, 24, 32 and 40 houses.
  Messages sharing a layout are correlated. Spatial results vary by seed.

## Results

5,136 trials, 123,264 source messages. The main matrix uses 8 through 40
houses in steps of four. The stress suite uses steps of eight. The table
shows the percentage of messages reaching every other client within 30 s,
pooled over the original three seeds. Different size mixes limit comparisons
between suites.

| Pattern | Stock core | MCRS off | Wide | Mixed | Guarded |
|---|---:|---:|---:|---:|---:|
| Random | 30.4 | 31.1 | 30.9 | 30.2 | 29.4 |
| Five seconds | 38.6 | 40.1 | 37.6 | 38.7 | 36.2 |
| Rush | 6.8 | 6.6 | 6.8 | 6.9 | 6.1 |
| Thirty seconds | 40.5 | 39.7 | 41.9 | 40.8 | 42.6 |

With five-second turns wide beat off on grids (23.8% vs 5.7%) and lost on
complete graphs (42.6% vs 56.3%). With 24–40 houses, changing wide from 16
to 48 hops raised the same metric from 1.0% to 7.1% on chains and 4.0% to
16.0% on rings. Trees and grids showed no change in that comparison.

## Separate clock tests

270 one-hour runs use the actual [host scheduler](TDMA.md), random unique
IDs and the same three seeds. Spatial links require both directions at
least −122 dBm. This simplified graph can be disconnected. Every 30 s we
check for the global minimum-ID root, phase error at most 100 ms and a
nonconflicting turn within two hops. The first 30 minutes are warmup.
Each steady row has 60 checks. Divide usable by samples for site availability,
everyone by checks for simultaneous readiness. The injected text loss model
here is independent of the flood suite. Do not multiply the two rates.

Forty-house grids had 100% usable site samples, stars 7.6% and complete
graphs 19.6%. The current 32-slot cycle cannot allocate 40 mutually exclusive
turns. The eight-hop clock depth also limits sparse layouts. Ideal five-second
pacing results do not establish that automatic scheduling can achieve them.
