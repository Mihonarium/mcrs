# Testing a neighborhood mesh

Each home has one indoor client and one roof relay. Success means every other
client received at least one copy. These experiments measure radio delivery.
They cannot establish that people have read their messages.

## Reproduce the experiments

Use the host prerequisites in [RINGS.md](RINGS.md) and Python 3.11 or later.
Point MC at a checkout of MeshCore repeater-v1.19.0.

```sh
for suite in size confirm extend dense large correlated load
do
  bash tools/rings/compare.sh "$MC" coverage "$suite" > "f-$suite.csv" || exit 1
done
python3 tools/coverage/summarize.py f-{size,confirm,extend,dense,large,correlated,load}.csv
```

The column named stock is MCRS with stock-style scheduling. The sweep uses
MCRS for the repeaters. The separate ring harness supports upstream C++.
The Bay preset inherits the base 10% transmitter budget. These are short runs
from a full budget. They do not test sustained depletion.

* Size compares 5 and 8 unscoped hops. Confirm, extend, dense and large use
  additional seeds and counts. The alert source is client 0 in each random
  layout. Ten distinct group packets with 48-byte payloads are submitted
  15 seconds apart. The all2, all3, all5 and all10 columns count successful
  nonoverlapping groups of that many sends, discarding any remainder.
  A recipient can hear any send in the group. Identical retransmissions can
  be deduplicated. This experiment assumes fresh packets.
* Load uses ten messages per client at one per minute, varying lengths from
  16 to 128 bytes, with simultaneous, random or evenly staggered starts.
  TX time sums transmissions across radios, including overlapping signals.
  The latency figure is the median across runs of the 95th percentile among
  successful recipient deliveries. A lost packet has no latency sample.
* Sites are uniform in a 5.45 by 5 km rectangle. There is no Berkeley terrain,
  street map, measured link data, public mesh or deliberate interference.
  At distance d in km the starting signal in dBm is -122.5 minus
  32 log10(d/R), with d floored at 25 m. R is a hypothetical roof range
  of 1, 2.5 or 5 km. Each indoor end costs 10 dB. Static scatter has 6 dB
  standard deviation plus 2 dB directional bias. Correlated shares part
  of the scatter by home and site pair. See sweep.py for additional fading,
  loss, background channel use and receiver settings. Repeated sends in
  one layout are dependent. Percentages are estimates over the tested
  layouts and traffic, with no guarantee for a particular installation.

At R=2.5 km and 5 hops, 16 homes reached everyone on 89.8% of single
alerts and 99.44% of two-send groups across 500 layouts. With shared
obstruction these were 90.75% and 99.3% across 200 layouts. For 64 homes
3,987 of 4,000 single alerts reached everyone across 400 layouts.
With 16 simultaneous senders, stock-style timing gave 32.3% and wide
35.64%. Staggering with stock-style timing gave 83.66%, ahead of wide
at 81.84%. Avoid assuming a single setting always wins.

## Use actual local measurements

Keep survey data private. Use sites.csv with columns id,lat,lon in decimal
degrees. Number clients 0 through N-1 and their corresponding relays N
through 2N-1. In probes.csv use tx,rx,probe,rssi. Record every scheduled
one-hop listening opportunity, leaving RSSI blank for a miss. Use the same
probe ID at all listeners for one transmission and never reuse it for that
sender. Omit radios that were not listening. Measure both directions,
at different times, with the intended antenna locations and settings.

```sh
python3 tools/coverage/calibrate.py sites.csv probes.csv survey
bash tools/rings/compare.sh "$MC" coverage measured --homes 16 --edges survey/edges.txt > measured.csv
python3 tools/coverage/summarize.py measured.csv
```

Replace 16 with the number of homes. The measured suite varies timing and
hop limits on one fixed graph. Its alert starts from client 0. Renumber to
test other origins. The layout count here represents timing seeds.
In links.json, routes require at least 20 observations and 80% reception
per directed link. Only relays forward. Check uncovered pairs, paths
exceeding five or eight relays, and pairs lost if each relay goes offline.
Relay overlap counts shared probes heard by neither, both or just one.
This measures complementary reception, not downstream delivery. The fit
is a descriptive regression using successful roof observations only.
The graph replay uses median received signal for any observed success
and generic simulated losses. Sparse successes may overstate reliability.
Missing directions use -160 dBm or are omitted. Review the measured
counts independently and validate on a second set of field trials.

## Optional companion check-ins

Install tools/coverage/requirements.txt in a virtual environment. Use a
JSON object mapping 1–32 names to 64-digit hexadecimal public keys already
stored on the companion. Use a dedicated serial companion with no other
client attached. The default command only validates the plan.

```sh
python3 tools/coverage/checkin.py roster.json < message.txt
python3 tools/coverage/checkin.py roster.json --send /dev/ttyACM0 --rounds 2 --replies inbox.jsonl < message.txt
python3 -m unittest discover -s tools/coverage
```

The second command transmits individual standard MeshCore direct messages,
one every five seconds or slower. It appends a unique tag per recipient,
keeps the total within 130 UTF-8 bytes, waits for ACKs and retries only
unconfirmed contacts for up to three rounds. A radio ACK stops retries.
With --replies the tool also requests an OK plus the tag, drains the
inbox including unrelated channel and contact messages into a new private
file, and listens for an additional 30 seconds if needed. A matching
direct reply counts separately. Exit 2 means some contacts remain
unconfirmed and exit 3 means missing requested replies despite delivery.
Neither an ACK nor a text reply proves who read the message. This is
separate from the group broadcast simulations. Test on a small roster
before use. Unit tests exercise the Python library with a simulated radio.

See [rooftop access and routing](ROOFTOP.md) for opt-in local channel access, measured backup selection, multipath check-ins and synchronized listening.
