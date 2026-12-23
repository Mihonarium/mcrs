# Solar P1 Bluetooth experiment

**Source for bench evaluation only.** One P1-Pro has run the earlier [fb6f201 plain ble build](https://github.com/Mihonarium/mcrs/commit/fb6f201668c7a1e317fd8f39d352529b4102e816) on the bench: pairing and a session from a laptop, private messages with receipts to a stock v1.18.0 companion, the USB terminal in use beside Bluetooth, and unplugging and replugging USB while on battery. No phone has paired with it yet. Range, endurance and the optional features are untested. This is a new combined role. Stock MeshCore separates the companion and repeater roles. Here one nRF52840 runs a restricted phone interface alongside MCRS forwarding on the same SX1262. No laptop is needed in the design once provisioned. The standard USB target remains the default.

**Administration is absent by default.** Use the plain ble feature for initial evaluation. [Admin build warnings and access guide](BLE-ADMIN.md) cover the additional authority and precautions. Never enter the local token in a chat, room or remote repeater console.

**Which commit to test first** — [9a50595](https://github.com/Mihonarium/mcrs/commit/9a5059501a269490f6a20e332a7bf1e424ff103d) on experiment/solar-p1-ble-usb keeps Claude’s original 16 KiB MCRSBLE1 banks and fixes boot and wear. Use the build instructions at that commit for that test. This descendant is a separate experiment with MCRSBLE2, new addresses, an explicit size-optimized Cargo profile and no automatic data migration. Neither version has been tested on hardware here.

## Before considering a device

Read [the hardware handoff](P1-PRO.md) first. Confirm the exact board, pinout, power controls, 32 kHz crystal, S140 7.3.0 installation, application origin 0x27000, filesystem boundaries, physical recovery procedure and matching rollback image. A P1-Pro label alone proves none of these. Leave unit B unchanged. The USB terminal runs beside Bluetooth when `usb.console` is on. The GPS supply starts off. Only ble-gps can turn it on. There is no Bluetooth update service or software bootloader entry. A working hardware reset and recovery path are essential. Do not replace a bootloader or SoftDevice to test this branch.

The BLE build never initializes writable LittleFS. Settings changed over USB or remotely therefore last only until the next reboot, and the reply says `Storage write failed: NotAvailable`. The optional ble-store build writes a separate journal. It needs an existing readable MCRS configuration, valid radio parameters and a nonempty remote password other than the factory default. Missing prerequisites leave the application idle. A stock node cannot be converted directly with this build. **The ordinary USB firmware can format flash on startup.** Follow the recovery and data-preservation checks before even considering it. Verify the effective regional radio configuration and forwarding policy separately. Use the same reviewed private MCRS_PROFILE for both builds because saved settings can be deltas. Generic defaults are unsuitable for Berkeley. Successful startup can cause radio traffic without phone activity.

## Offline build

Use separate builds for USB and BLE. Rust 1.100.0, thumbv7em-none-eabi, GNU nm and Python 3 were used for offline checks. Run from the repo root with Bash. The first test uses fixture defaults. For any hardware candidate set MCRS_PROFILE to an absolute private profile path before building. Keep logs, Cargo intermediates and binaries private. The passkey is embedded and recoverable. Use a distinct random six-digit passkey per device and keep it locally.

```bash
cargo test --locked -p mcrs-repeater --features companion --lib
cargo test --locked -p mcrs-repeater --features phone-radio,phone-admin --lib
cd platform/nrf52840
read -rs -p 'Local six-digit BLE passkey ' MCRS_BLE_PIN
export MCRS_BLE_PIN
cargo build --locked --profile ble --no-default-features --features ble --bin mcrs-solar-p1-ble
unset MCRS_BLE_PIN
python3 ../../tools/check_p1_ble.py target/thumbv7em-none-eabi/ble/mcrs-solar-p1-ble
cargo build --locked --release --bin mcrs-solar-p1
```

The checker examines the ELF layout and six interrupt vectors (seven with --gps). It cannot prove SoftDevice runtime RAM requirements, boot, radio safety or device compatibility. No image conversion or flashing is performed.

## What the phone can do

[MeshCore companion wire reference](https://github.com/meshcore-dev/MeshCore/blob/a2921870ce519bc05db29e1a8aa6d717ba19624c/examples/companion_radio/MyMesh.cpp). The plain build reports protocol 8. Admin builds advertise 14 when the full device-info response fits, so clients can discover command 66. Both implement subsets. Verify the exact app version. The pinned [FerrixCore wrapper](https://github.com/navmad/FerrixCore/tree/6b3152f7700b2100fceb5f4cea8427c28747c100/vendor/nrf-softdevice) avoids conflicting interrupt definitions. Nordic S140 is still a separate binary.

- One phone, MeshCore-P1- followed by two public key bytes in hex. Nordic UART, one frame per write or notification. Subscribe and negotiate ATT MTU 247. Device info needs 83 and contact records need 151. A queued message larger than the connection limit requires reconnecting with a larger MTU. Oversized unsolicited updates can be dropped. Resync explicitly.
- Authenticated encrypted pairing with a 16-byte link key and a static passkey. A successful new pairing replaces the last bond. No assurance of LE Secure Connections or resistance to radio denial of service.
- Initialization, name, battery, forward-only time setting, basic statistics, path hash width and manual contact settings. The companion and repeater share one identity. A chat advert and a repeater advert may replace each other in other clients. Test this before using both roles.
- Normally 80 contacts. Contact synchronization, edits, removal, path reset, lookup, signed advert import, cached advert export and sharing. Auto-add requires manual mode off and a type mask. Optional eviction skips favorites, active exchanges and senders of unread direct messages. Manually entered records alone cannot supply a signed advert.
- Forty 128-bit channel slots, Public initially in slot zero, private channels and binary channel data. Public is readable and forgeable. Verify the slot and key after every restart before sending anything sensitive. Changing a key clears queued messages for that slot.
- Up to 158 UTF-8 bytes total across the sender name and channel text, up to 160 text bytes in ordinary direct messages. Packet size and path length can impose tighter limits. The USB sender has separate limits.
- Encrypted direct messaging to contacts, duplicate suppression, ACK reporting, path learning from matched replies and client-driven retries. Up to 16 pending receipts for 120 seconds. Matching local messages stop at the destination. Unmatched traffic still goes through forwarding policy.
- Status, telemetry requests, path discovery and route tracing. Traces use 1-, 2- or 4-byte hashes. Up to eight pending traces, with matching tag, auth value, path and exact hop count required for a result. Trace results are diagnostic and do not authenticate the route.
- With administration enabled and unlocked, remote login, binary and anonymous requests, remote text commands, room login and catch-up. Up to eight sessions with one pending request per peer, eight total. Room keepalives share one scheduler. Remote login to a repeater without keepalives is tracked locally for 30 minutes. Logout clears local state. The remote peer decides when its own login expires. See [Terp comparison](TERP.md).

### What a receipt means

A successful send command means local queue admission. A MeshCore acknowledgement is a short radio-level indication. It cannot establish durable storage, phone delivery or human reading. Channel messages have no individual receipts. The radio task receives while the phone is away. The standard 80-message inbox reserves four entries for direct traffic. New direct messages with no room are left unacknowledged. Bluetooth stack acceptance dequeues the message, so a disconnect during delivery can still lose it. Contact removal also removes queued direct messages from that peer.

### Optional build switches

Replace the feature list in the BLE command above. Keep all additions off initially.

| Features | Behavior |
| --- | --- |
| ble | RAM-only contacts, settings, inbox and bond. Reboot loses them. Radio configuration comes from MCRS. |
| ble,ble-store | Adds two alternating 32 KiB banks at 0xC4000 through 0xD3FFF. Run the ELF checker with --store after the filename. |
| ble-admin | Optional command 66 and privileged requests. Requires a separate secret verifier. See [admin guide](BLE-ADMIN.md). |
| ble-admin,ble-radio | Allows temporary radio parameters and power changes after boot on 902–928 MHz. The entire nominal bandwidth must fit, and boot power is the ceiling. |
| ble-store,ble-admin,ble-radio | All three additions, with ble implied. Use --store for the checker. |
| ble-large | RAM only. 350 contacts, 40 channels, 256 inbox entries. Eight cached signed adverts. Cannot combine with ble-store, ble-service or ble-room. Test heap and stack under load before use. |
| ble-gps | Includes ble-admin. UARTE0 RX P1.12 at 9600 baud, active-high P1.05 enable. Pass --gps to the checker. Verify the actual board wiring. |
| ble-room | Includes ble-admin. Dedicated room key, 32 members and 32 posts. Reduces contacts and inbox to 64 each. |
| ble-subscriptions | Up to four authenticated radio administrators can subscribe to scalar sensor changes for up to one hour. Needs a flood-enabled named region and periodic sensor sampling. |
| ble-service | **Bench only.** Includes ble-admin. Exposes identity export, signing and other sensitive operations after unlock. See [warnings](BLE-ADMIN.md). |

The BLE linker reserves everything above the exclusive application limit 0xD4000, lowered to 0xC4000 with ble-store. The old application may occupy the new banks. An installation may leave old code there, or overwrite data when switching builds. Verify actual flash layout and backups independently. Never assume erased space. Command 20 reports a 32 KiB logical store when enabled and zero capacity in RAM-only fallback.

**Storage is opt-in and plaintext at rest**, including channel keys, pairing material and unread messages. S140 writes the inactive bank, checks readback and commits last. A torn save bearing the full journal magic can be reused. Foreign bytes, partial magic or read errors disable writes to both banks for that boot. A readable valid bank can still be used. Failed decoding or a different identity starts a clean in-memory companion. This does not relax repeater provisioning requirements. Do not erase unknown pages.

Pairing, channel, contact membership, names, flags and preference changes are polled every 30 seconds. Routes, positions, timestamps, message and cursor changes alone wait six hours after boot or the last save, then are checked every 30 minutes until dirty. Any save includes both classes. Four initial write credits replenish at one every three hours, up to four. Failed attempts consume credit. This limits continuous churn to eight attempts per day after the burst, or four total per day for message-only churn. With successful alternating saves that means four or two erases per bank per day respectively. Reboots refill credits and failed writes can repeatedly target one bank. These are scheduling bounds, not measured lifetime. A power cut may lose changes, restore removed contacts or replay already-read messages. A receipt confirms RAM acceptance. Firmware installation can overwrite the journal. The clock, cached adverts, pending requests, receipts and live sessions are volatile. Validate flash wear, stack space, watchdog timing and recovery on a sacrificial bench device before enabling storage outdoors.

Radio changes wait for the radio loop and are temporary even with storage enabled. A failed retune attempts rollback. Failure of rollback requests reboot. Unlocked admin commands can change selected live repeater settings until reboot. The range check is a hardware guard, not regulatory validation.

## Stock command coverage

All 59 numbered commands in the pinned companion source have dispatch paths across these profiles. The table describes differences that matter for interoperability. A recognized command does not establish app parity.

| Command IDs | Behavior and constraints |
| --- | --- |
| 1–10, 13–18, 22, 30–32, 42, 56, 58, 59, 61, 62 | Chat, time, names, coordinates, contact and channel management, statistics, path and binary data. Volatile signed advert cache. Clock cannot be set backwards. Live raw, control and packet log notifications are best effort. |
| 11, 12, 21, 43 | Writes require unlock. Radio changes require ble-radio. Tuning scales the shared airtime ceiling down to whole percentages without exceeding the operator limit. The stock signal score and delay curve apply to flood forwarding only. Incoming local delivery stays immediate. |
| 26–29, 36, 39, 50, 52, 57, 66 | Peer login, status, traces, telemetry, binary and anonymous requests, discovery and allowlisted CLI. See [access rules](BLE-ADMIN.md). |
| 38, 40, 41 | Manual contacts, one extra direct ACK, advertised position, GPS settings and opt-in telemetry. Nonzero telemetry modes require unlocked admin. Contact flags and request masks further restrict replies. The base permission is mandatory. Only sensors on the board can supply readings. |
| 54, 63, 64 | Temporary override clears on disconnect. A default scope can persist. A routing scope is not access control. Unscoped packets remain receivable. |
| 60 | Reports no companion repeat ranges. MCRS handles forwarding separately. |
| 19, 23–25, 33–35, 37, 51, 55, 65 | Bench service only. No arbitrary packet priority override, persistent key import, device-wide factory erase or permanent PIN change. |

The GPS parser handles checksummed GGA and RMC sentences. Use the custom variables gps (0 or 1) and gps_interval (seconds, 0 for continuous). Last known coordinates can outlive a fix. Disable both location advertisements and location telemetry to stop sharing them.

The [room](TERP.md) requires MCRS_ROOM_SEED (32 independent random bytes encoded as lowercase hex) and MCRS_ROOM_PASSWORD_SHA256 (lowercase hex SHA-256 of the exact ASCII join password, no newline). Use 15 random printable characters, distinct from all management credentials. The seed is embedded in the image. Unlock local admin and use room status or room advert. The service itself can answer radio logins whenever compiled and provisioned. Room membership is volatile. Posts up to 151 bytes are included in the slow journal class. A join password grants posting rights. There is no per-member administration, permanent archive or automatic mirroring of channel traffic.

Open gaps include full stock repeater CLI coverage, persistent repeater edits while S140 is active, exact scheduling and notification behavior, unrestricted factory operations, OTA and physical phone verification. No OTA or bootloader control is provided.

## Verification and remaining bench work

Offline tests exercise corrupted messages, lost ACK and retry, learned direct routes, private text and binary frames, contact backpressure, registration and status against the MCRS repeater handler, interrupted snapshots, full inbox, room retry after restart and deferred retune failure. These use software peers and fixture data. They do not measure real RF, S140 scheduling, flash endurance or app compatibility.

After independent board and recovery verification and authorization for live testing, use one bench unit. Confirm boot stability, watchdog, wrong PIN rejection, correct pairing, service discovery, MTU, app initialization, battery and radio settings. Test disconnect, re-pair, full contact and message queues, two-byte paths, concurrent forwarding and private messages both ways against a known stock endpoint in isolation. Verify identity, settings and rollback. Measure current and phone range from indoors with the enclosure closed. Do not use the public mesh for load tests.

## Reproducing extended host checks

Run from the project root with the same pinned sources as the build. Test these separately since the large RAM profile and room journal have different budgets.

```bash
cargo test --locked -p mcrs-repeater --lib
cargo test --locked -p mcrs-repeater --lib --features phone-radio,phone-admin,phone-service,phone-gps,phone-room,subscriptions
cargo test --locked -p mcrs-repeater --lib --features phone-radio,phone-admin,phone-service,phone-gps,phone-large,subscriptions
python3 -B -m unittest discover -s tools -p test_ble_admin.py
```

For the journal test use a disposable test configuration with a known recovery path. Verify interrupted writes, a foreign bank beside a good bank, battery-only reboot, restored bonds and pairing after fallback. Compare flash readbacks before and after. A successful link does not establish available runtime heap, stack margin or flash endurance.

See [Courier and local range checks](COURIER.md) for optional host-side
signed mail and a separate local Bluetooth measurement tool. Ordinary
MeshCore apps do not implement Courier.
