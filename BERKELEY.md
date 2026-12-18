# Berkeley check-in benchmark

See [BERKELEY-RESILIENCE.md](BERKELEY-RESILIENCE.md) for the subsequent RF audit, optional repair and outage-placement experiments.

3,740 simulations, 89,760 source messages. Use this suite for deployment
experiments. The other graph fixtures remain available for regression tests.
The model has real census geography and terrain but no field calibration.

## Reproduction

With the host dependencies in [TDMA.md](TDMA.md), Python 3.12 and a MeshCore
repeater-v1.19.0 source checkout in MC, run the following. The Census ZIPs
and nine Mapzen terrain tiles take about 363 MiB. Use a dedicated directory.

```sh
python -m pip install numpy==2.3.5 Pillow==13.0.0
bash tools/coverage/fetch_berkeley.sh /tmp/berkeley
for suite in screen refine validate compact spacing siting; do
    bash tools/rings/compare.sh "$MC" berkeley /tmp/berkeley "$suite" > "/tmp/berkeley/$suite.csv" || exit 1
done
python tools/coverage/berkeley_summary.py /tmp/berkeley
python -m unittest discover -s tools/coverage
```

The reader uses the 2024 California TIGER/Line tabulation block DBF and
2020 Census place assignment 06000. Sample distinct blocks proportional
to 2020 housing count (1,219 populated-by-housing blocks, 52,331 units).
Use block internal points as proxies for addresses. This does not model
multiple friends living in the same block or social clustering.

The terrain source is [Mapzen Terrain Tiles](https://registry.opendata.aws/terrain-tiles/)
in Terrarium format at zoom 13. Estimate terrain obstruction on 128 interior
points per path with a single knife-edge approximation at 910.525 MHz.
Assume 8 m roofs and 1.5 m clients. Near endpoints ignore obstacles within
30 m. Use a 25 m distance floor. A roof path has nominal mean −122.5 dBm
at 1.3 or 2.5 km before obstruction, distance exponent 3.2, correlated site
and path scatter, directional variation and 10 dB per indoor endpoint.
The two distances are sensitivity assumptions. Buildings, vegetation and
actual antenna installations remain unmeasured. Terrain and empirical loss
can overlap. No address-level prediction is justified.

## Experiments

Each of 8, 16, 24, 32 or 40 homes sends once. access uses imposed five-second
turns, random distributes starts across the same window, quiet uses 30 s
turns. See [HOUSES.md](HOUSES.md) for radio assumptions. No automatic timing,
repair, acknowledgments or retries. A message is complete if every other
home gets the frame within 30 seconds of submission. Worst is the least
successful receiver in each run. Airtime sums over all transmitters and
includes simultaneous signals. The check-in wait before submission is extra.

* screen and refine use four layouts per size (610–613). validate, compact,
  spacing and siting share ten different layouts per size (710–719).
  Counts across sizes and modes are correlated. These are exploratory comparisons.
* cpp uses the upstream C++ relay fixture. off and wide use MCRS. Other modes
  use off. Default encrypted body is 48 bytes. short uses 32, mini uses 16.
  Compact frames carry less information. No compression benefit is assumed.
* roof submits from the rooftop radio. dual counts the first copy at the
  indoor client or its roof. This assumes a working local connection for
  displaying the roof copy. Other modes score indoor client reception only.
* cover2 and cover3 limit relays via a greedy bidirectional coverage rule
  with a bridge heuristic. This did not consistently preserve delivery.
* plan2 adds two roofs selected from 20 extra housing-weighted candidates
  using estimated terrain and distance before random link scatter. random2
  uses the first two candidates. Original mean links are unchanged. The
  planner is a simulation experiment, not a recommended rooftop list.

## Findings

For stock with 40 houses, individual delivery rose from 87.37% at random
starts to 93.92% at five seconds to 98.29% at 30 seconds in the stronger
model. Complete delivery was 62.5%, 70.25%, 72%. The weaker model gave
21%, 30%, 30.75% complete delivery. A single poorly connected home matters
even on a quiet network.

For 40 houses at five seconds, stronger links and MCRS off, reducing the
encrypted body from 48 to 16 bytes cut summed airtime per message from
8.58 to 4.93 s. Complete delivery changed from 68.75% to 71.25%.
In the weaker model it went from 28.25% to 26.75%. Across sizes in the
weaker model, adding two planned relays raised complete delivery from
19.92% to 28.58% versus 23.17% with two random relays. In the stronger
model the respective numbers were 67.5%, 71.25% and 68.83%.

## Optional size limits

channel.py, roof.py and coordinate.py accept --compact 16 or --compact 32.
These enforce at most 9 or 25 UTF-8 bytes total for sender name and message
after accounting for the timestamp, type and separator. Oversize messages
are rejected before sending. The channel.py dry run cannot check the radio's
name. The existing --short flag still allows 41 bytes. All use stock text
frames. No firmware default, frequency or on-air protocol changed.
