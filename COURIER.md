# One roof per house

Use an ordinary MeshCore app with the combined MCRS companion and repeater
for the first local tests. A second indoor LoRa hop is unnecessary if the
phone can reach the roof. Check the intended rooms with closed windows
and doors, at the final mounting position, before relying on that link.
A device can receive while disconnected. The RAM inbox is finite and a
successful BLE notification can precede durable storage on the phone.
See [BLUETOOTH.md](BLUETOOTH.md) for setup and recovery limitations.

## Independent Bluetooth measurement

Python 3.12, meshcore==2.3.25 and cryptography==50.0.0 were used for host
tests. Install in a private virtual environment. From tools run
`python -m unittest test_courier` with no hardware. For an explicitly
authorized local test on an already provisioned, paired device, close the
phone app first. Use a separate output path per location.

    python ble_range.py bedroom.jsonl --live ADDRESS FULL_RADIO_PUBLIC_KEY_HEX
    python ble_range.py bedroom.jsonl

The first command makes a real BLE connection and performs 30 battery
queries spaced 20 seconds apart. It sends no LoRa commands. Normal firmware
activity can still transmit. The second command analyzes an existing log
offline. Count failed attempts, longest failure run, and successful p95
latency including reconnects. One session measures one adapter and location.
A laptop result cannot establish phone performance. Repeat with the actual
phone, including lock, wake, reconnection and inbox sync. For independent
one-hop LoRa data use tools/coverage/calibrate.py, retaining missed probes.

## What a sender label means

- Ordinary group texts carry a name and clock value supplied by the sender.
  Anyone with the group secret can supply them. Public is public.
- A normal DM is checked using a shared contact secret and a short 16-bit
  authentication tag. Verify full contact keys independently. A signed
  advert associates a key with advertised data. Neither a nickname nor a
  short key prefix establishes a person's identity. The two DM endpoints
  share the authentication material. A forwarded transcript cannot prove
  authorship. Static keys provide no forward secrecy.
- Room attribution depends on the server. Server ordering or a four-byte
  author prefix does not independently authenticate the original author.
- Courier verifies Ed25519 over the exact post, including the claimed
  creation time, type, sequence, author and destination, scoped to the
  ordered signing roster and channel fingerprint. The signing key is
  separate from the radio key. Verify all full signing keys out of band.
  Signatures authenticate keys, including anyone controlling them.
  A recipient can disclose a verifiable copy. Encryption is only whatever
  the underlying MeshCore transport supplies.
- A receipt signs a 128-bit SHA-256 digest of the signed post. The supplied
  receiver commits the post and outgoing receipt atomically. A modified
  recipient can sign without saving. Missing receipts mean unknown.
  No receipt establishes human reading, global agreement or availability.
- All times are Unix seconds. For outbound posts local means creation.
  For inbound posts it means first complete local verification. The offered
  table records local command acceptance per fragment. Receipts store
  recipient claims and sender observation times. With a trusted receiver
  clock accurate to ±e, a post seen at t existed by t+e. A claimed time
  can be wrong, and a delayed copy can arrive after an earlier broadcast.
  There is no authenticated first network transmission time or global clock.

## Optional experimental host mailbox

Use a dedicated companion and a single service per mailbox. This consumes
the device inbox, including unrelated traffic which is discarded. It owns
the BLE connection. It cannot run beside the stock phone app on that radio.
It requires an always-on host for continuous service. No admin feature,
key export, firmware flash or writable device storage is required.
Do not run on a public channel. Provision a dedicated random private
16-byte channel key offline, and enter the chat contacts on every radio.
Do not change channels or contacts during a session. The bridge checks
the channel on connect and rejects the default Public and zero secrets.
It cannot tell whether another key is public.

On each host run `python courier_ble.py ~/private-mail keygen` once.
Exchange the printed public keys independently. Put group.json in that
directory. Replace placeholders with lowercase hex. All members must use
the same ordered members list and channel hash, the full SHA-256 of the
raw 16-byte channel key. Channel indices can differ. Local lists only the
already paired radios at this house. Every radio key must be unique.

    {
      "channel": 1,
      "channel_hash": "64 hex digits",
      "members": [
        {"sign": "A signing public key", "radios": ["A full radio key"]},
        {"sign": "B signing public key", "radios": ["B full radio key"]}
      ],
      "local": [{"address": "A BLE address", "radio": "A full radio key"}]
    }

Use a protected directory outside the checkout. The SQLite database and
WAL contain plaintext. Protect the raw private key, backups and host.
Never clone a live identity or roll the database back. For membership
changes or lost state start a new group with fresh secrets and signing
keys. The service rejects a mismatched database. There is no automatic
revocation, secure deletion or recovery of lost signing keys.

    python courier_ble.py ~/private-mail send "Water available"
    python courier_ble.py ~/private-mail show
    python courier_ble.py ~/private-mail pull 1
    python courier_ble.py ~/private-mail serve --live

Only the last command opens BLE and can cause actual radio transmissions.
The others operate offline and queue work for the service. A running service
can pick up queued work immediately. Member numbers start at zero. Pull
asks one original author for one pending post. Repeat no faster than once
a minute per author. Local BLE failures cycle through configured companions.
Repairs rotate known remote chat radios. This cannot detect all silent
radio outages or provide a disconnected third-party cache.

Posts of 1–512 UTF-8 bytes use stock group data (developer type 65535).
Repairs, pulls and receipts use stock direct text starting with !M1.
Only Courier understands these frames. A DM without a known route can
still flood. Each post has 75 bytes of signed envelope overhead, plus
18 bytes per fragment. A 114-byte text takes two group frames and up to
39 signed return DMs in a 40-house group, before repairs or radio ACKs.
This can overwhelm a busy network. Treat as a small-group prototype.
The service attempts one frame per ten seconds, with staggered receipts,
two automatic repair rounds per missing recipient and later explicit
pulls. Queue acceptance can fail or be lost in transit. Duplicate posts
are not displayed twice. Partial assemblies expire after an hour. There
are 512 partial slots and a 10,000-post limit. Monitor free space. A full
archive or outbox can stop service. The host journal cannot recover a
post lost before host ingestion without a retry from the original sender.

This code has only been exercised offline with software peers and mocked
BLE events. Real radio, background mobile operation, timing under load,
power cuts on flash hardware and long-term storage remain unvalidated.

## Optional relay planning for ordinary channel text

From tools/coverage run `python selective.py 8 probes.csv` for eight
roofs numbered 0 through 7. CSV columns are tx,rx,probe,rssi. Include
each directed one-hop opportunity, with a blank RSSI for a miss. Require
at least 20 samples per pair, taken with the intended installation. Links
with at least 80% reception enter the planning graph. These are heuristic
thresholds. The planner rejects incomplete surveys and recommends no
standby nodes if the remaining graph cannot connect every site. It does
not contact any device. Standby affects multi-hop channel text only.
Simulation holds that designation constant. The actual experimental roof
control expires after 30 seconds unless renewed. It is independent of
the patient busy-check policy and the host mailbox.
