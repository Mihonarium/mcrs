# Rooftop access and route experiments

For automatic offline scheduling without a roster, see [Distributed TDMA](TDMA.md).

All new behavior is opt-in. Existing companions and repeaters use their usual
wire format. The stock phone app does not implement the scheduling or history
tools here. The rooftop interface is a local USB text terminal, separate from
the stock binary companion interface. It does not provide BLE pairing, a phone
UI or private messages on the repeater. Keep a standard companion for DMs.

## First trial

Start with ordinary repeaters and measure coverage in both directions. Set up
Python 3.11+ on a local computer with its own backup power. Use a dedicated
serial connection per radio. In these examples ACM0 is a stock companion and
ACM1 is an MCRS relay with USB console enabled. Adjust the names locally.

```sh
python3 -m venv .venv
. .venv/bin/activate
python -m pip install -r tools/coverage/requirements.txt
python -m unittest discover -s tools/coverage
```

For group check-ins, assign houses unique zero-based numbers. Give all hosts
the same count and synchronized UTC clocks. Each gets a five-second turn
starting 100 ms after its boundary. House 3 of 16, counting from zero, runs
the following commands. Only the second command transmits.

```sh
echo 'Checking in' | python tools/coverage/channel.py 0 --short --turn 3/16
echo 'Checking in' | python tools/coverage/channel.py 0 --short --turn 3/16 --send /dev/ttyACM0
```

A full cycle takes 80 seconds for 16 homes. Skip turns for urgent traffic.
Without turns the channel tools add zero to three seconds of random delay.
Use --jitter 0 for immediate submission. Modem checks can still delay a send.
--short limits ciphertext to 48 bytes, allowing 41 UTF-8 bytes for sender name
plus text. Otherwise these tools allow 57 bytes total. The channel sender
reads the selected key from the companion to identify matching forwarded
packets. A matching forward confirms only that a repeat was heard. With
--retry, silence for 8–16 seconds permits one fresh broadcast, waiting for
the next turn if configured. A disabled RX log or missed echo may cause a
duplicate. Exit 2 means no repeat was observed.

## Optional relay features

Set `set congestion wide` on test relays for the baseline used in these runs.
Record the prior setting. Try coordinated windows only if most check-ins are
scheduled. The relay host can operate without a channel key.

```sh
python tools/coverage/roof.py /dev/ttyACM1 --access --echo-guard
```

* --access asks this relay to hold forwards during the first second of each
  five-second period. It also delays forwards that would cross the boundary
  when packet airtime plus 30 ms is at most 3750 ms. The extra 0–250 ms after
  opening spreads out queued transmissions. Local traffic and other radios
  can still transmit. A single demodulator cannot tell who is transmitting
  before acquiring the packet. The 20% window is a cooperative pause in
  forwarding. It does not modify the transmitter duty budget.
* The USB host sends UTC phase every 30 s. A round trip longer than 80 ms
  aborts the session. The schedule expires 90 s after the last refresh.
  USB timing cannot detect an inaccurate host clock. Test holdover offline.
* --echo-guard remembers up to 96 successfully transmitted group text flood
  signatures for up to ten minutes. This prevents delayed copies from
  restarting floods after the ordinary 15 s cache expires. Repeating identical
  frames can be suppressed. Fresh stock timestamps produce new packets.
  Direct traffic, ACKs, group data and adverts keep their normal cache rules.
* For local two-way channel access, put the 16-byte channel key in a private
  file as 32 hex digits. Run the following instead of the previous process.
  It uses ordinary unscoped, one-byte-path group text. Do not use this
  terminal for traffic that must remain region-scoped. The local host
  handles encryption. A channel name in a message does not authenticate its
  author. The eight-frame receive queue drops its oldest frame on overflow.

```sh
python tools/coverage/roof.py /dev/ttyACM1 --key channel.hex --name Alice --short --turn 3/16 --access --echo-guard
```

Use `/send Hello` or `/quit`. Queue admission does not establish delivery.
Do not start every roof at once without jitter. Do not expose the privileged
terminal to a network. Exit the tool before using the serial console directly.
`roof status` reports holds, matching echoes and queue overflow. `roof off`
clears the inbox, access schedule and extra cache. Normal tool exit sends it.
After an unclean disconnect the cache and inbox may remain until disabled or
rebooted. All roof controls are volatile. Restore the previous congestion mode
separately with `set congestion off` or the mode recorded at installation.

## Multiple paths for direct messages

The check-in tool described in [COVERAGE.md](COVERAGE.md) can use a separate
private cache per companion. Without --routes it retains the old behavior.
During quiet periods sample a contact's path from the radio. Omit --probe
to inspect history without opening the device.

```sh
python tools/coverage/paths.py paths.json "$CONTACT_PUBLIC_KEY" --probe /dev/ttyACM0
python tools/coverage/checkin.py roster.json --routes paths.json --rounds 3 --send /dev/ttyACM0 < message.txt
```

The tool learns device routes and explicit discovery results, up to eight
per contact, ignoring entries older than a week. It ranks routes by smoothed
ACK success, hop count as an airtime proxy, ACK latency and age. On a retry
it penalizes shared hop prefixes. Hash collisions can make unrelated paths
look similar. With three rounds it tries two distinct routes if available
then floods once. If no unused path exists it can fall back to flooding
earlier. Only unconfirmed contacts are retried. A missed ACK can be a failure
on the return path. The tool changes stored paths on the radio, including
resetting a path for fallback. Use a dedicated companion and only one writer.
Restore a preferred route through the contact UI or allow normal discovery.

## Choosing backup repeaters

Run the survey in COVERAGE.md. The backup_candidates field is a greedy
proposal based on directed links with at least 20 samples and 80% reception.
It removes a roof from the preferred forwarding set only if all pairs remain
connected within five hops and every remaining single-roof outage preserves
the originally reachable pairs for that outage. No proposal is made if
baseline reachability is incomplete. Test the proposal with independent data.

On a verified redundant roof only, use `set congestion backup`. The relay
waits three additional packet times on group floods if it has recent evidence
from two peers with at least three observations each. It cancels a pending
forward only upon two distinct matching next-depth copies of that packet.
After 60 seconds without qualifying peers the extra delay and cancellation
stop. Hashes and timing observations are hints, not proof of downstream
coverage. Do not enable on critical bridges. This is a distributed heuristic
for reducing repeats, with no new tree management packets.

## Reproduction

Use the toolchain in RINGS.md and a checkout of MeshCore repeater-v1.19.0.
The vector test uses upstream Utils.cpp with OpenSSL adapters. Simulated
stock relays use the host forwarding adapter described in RINGS.md.

```sh
bash tools/coverage/stock-frame.sh "$MC"
for suite in access validate echo refine interop
do
  bash tools/rings/compare.sh "$MC" coverage "$suite" > "$suite.csv" || exit 1
done
python tools/coverage/access_summary.py access.csv > access-summary.csv
python tools/coverage/access_summary.py validate.csv echo.csv refine.csv interop.csv > validation-summary.csv
```

Each home sends ten times. The access suite uses 40 correlated synthetic
layouts per size with 2.5 km nominal roof reach. Burst, jitter in seconds,
random and evenly spaced slots use one minute per round. The access schedule
uses one round per five seconds times the number of homes. Compare modes
within a schedule. In roof cases the source is on the roof, recipients are
the other indoor clients. Reported delivery is radio reception, with no
application retries. The model uses an idealized maintained phase with local
oscillator drift. It does not emulate USB latency, phone background behavior,
real terrain, persistent interference or long-duration budget depletion.

The remaining suites reuse 30 new seeds per size and range. Only the relay
code changes in the interop comparison. Wide uses MCRS wide scheduling,
listen adds the pause, half enables it on alternating MCRS relays, offset
shifts relay clocks by -500 ms. Combined adds both roof-originated traffic
and pauses. Guard extends group duplicate memory alone, guarded also adds
pauses and guardroof moves that sender to the roof. Short and shortroof
use fixed 48-byte ciphertext instead of the 16–128 mixture. Backbone tests
backup selection using synthetic links at or above -116 dBm. Pruned combines
it with guarded. Stock_cpp uses the stock adapter for all relays. Mixed
alternates stock and MCRS roofs. Mixed_access adds pauses on MCRS roofs,
mixed_guarded also extends their duplicate memory. All results are conditional
estimates. The unit tests cover multipath decisions separately from these
broadcast simulations.
