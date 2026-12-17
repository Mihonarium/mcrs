# USB field controller

This branch includes an experimental Solar P1 firmware build and Linux host
tools. The controller runs on a USB host at the roof. Forwarding continues
without it. No RF testing or P1-Pro board validation has been performed.
Verify the exact board, bootloader and application address before installing
any image. Back up settings and a working image. Use a private test network
and configure each radio first following CONFIG.md. Check that USB is enabled,
the intended radio settings are active, the password is changed and repeat
is on. Avoid sharing config exports, survey logs or keys.

## Chat

Install Python 3.12, pyserial and pycryptodome. Use one exclusive USB owner
per radio. The channel key is 32 hexadecimal characters in channel.hex.
Run commands from the repository root. Use /send TEXT, /code safe or /quit.

```sh
python tools/coverage/fleet.py inspect /dev/ttyACM0
python tools/coverage/live.py /dev/ttyACM0 --name H1 --site 1 --key channel.hex --retry
python tools/coverage/live.py /dev/ttyACM0 /dev/ttyACM1 --name H1 --site 1 --key channel.hex --mode split
```

Single-radio retry waits 8–16 seconds for a matching group echo. It sends at
most one new timestamped copy. This can cause duplicate displays and cannot
prove delivery. Closing the process cancels pending retries.

On two radios use the same channel order at every site. Split assigns the
sender by site number modulo two. Duplicate queues the same ciphertext on
both radios. The helper listens to both, merges exact copies and continues
on the survivor after a polling failure. It does not bridge floods. Each
radio must already be configured on its own frequency with matching peers.
Check antenna isolation and desensitization before relying on this setup.
A standard single-radio companion hears only its configured frequency.
Neither radio switches channels automatically.

## Measure and stage

For eight synchronized hosts numbered 0–7, start the following within one
minute of each other, substituting the local site and path. Twenty-five
probes at 40-second intervals leave room for missed survey windows.
Use at least 30 + 25 × 5 × N seconds for N sites, plus start-time skew.

```sh
python tools/coverage/survey.py record /dev/ttyACM0 --site 1 --slots 8 --send 25 --seconds 1200 --key channel.hex --log h1.jsonl
python tools/coverage/fleet.py plan current/*.jsonl > plan.json
python tools/coverage/fleet.py stage plan.json 1 /dev/ttyACM0
python tools/coverage/fleet.py stage plan.json 1 /dev/ttyACM0 --write
```

Collect one complete log per site into current. Each directed pair needs
20 eligible observations. Keep the plan for rollback. The first stage command
previews. Adding --write persists changes and verifies in-memory config
readback. Reboot locally and inspect again to verify persistence. For a
reversal after reboot, repeat stage with --rollback --write and reboot again.
A failed write or pending change needs local inspection before continuing.
Use only trusted logs and plans. The profile compares public identity and
radio settings but does not sign files. Plans expire after 24 hours except
for rollback.

Power drops from 22 to 18 dBm only when all observed outbound links achieve
at least 95% delivery, minimum 7 dB SNR, and the planner permits reduction.
This conservative experiment never automatically raises power. Re-survey
after a change. For group SF selection, measure alternate SF first, then
return all radios to current settings and survey again.

```sh
python tools/coverage/fleet.py plan current/*.jsonl --alternate alternate/*.jsonl > plan.json
```

Only SF7 versus SF8 is supported. The alternate must improve average directed
probe delivery by at least five percentage points without lowering the worst
link. This heuristic measures one-hop reach and omits flood airtime costs.
Review the plan, stage at every site and schedule a common reboot including
companions. A partial transition partitions the group. Use a separate fallback
channel during testing. There is no distributed atomic switch or automatic
rollback for persistent radio changes.

## Temporary relay selection

When no profile change is proposed, pass --plan plan.json to single-radio
live.py to enable temporary standby on selected redundant roofs. The planner
caches directed edges with at least 95% delivery and minimum 0 dB SNR. It
checks reachability after each single relay outage before pruning. It cannot
predict multi-site failures. A standby roof still repeats first-hop group
traffic. It skips subsequent ordinary group text floods matching the one-byte
channel hash, which can collide across groups. Use only on a private network.
Host renewal runs every 10 seconds. Standby expires after 30 seconds without
renewal or immediately on roof off. This is independent of persistent repeat
settings. No per-message source routes or over-the-air control were added.

## Verification

```sh
cargo test --locked -p mcrs-repeater --lib --no-run --message-format=json > build.jsonl
export MCRS_BRIDGE=$(python -c 'import json;print(next(x["executable"] for x in map(json.loads,open("build.jsonl")) if x.get("executable")))')
python -m unittest discover -s tools/coverage -v
make solar-p1-uf2
```

The serial integration test runs two Rust console instances with in-memory
storage behind Linux pseudo-terminals. It verifies queue admission and saved
settings, without asserting RF delivery. The other tests cover receipt merging,
retry cancellation, profile checks, slot timing and plan selection.
