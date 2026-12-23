# Solar P1 Bluetooth experiment

**Source for bench evaluation only.** One P1-Pro has run the plain ble build on the bench: pairing and a session from a laptop, private messages with receipts to a stock v1.18.0 companion, the USB terminal in use beside Bluetooth, and unplugging and replugging USB while on battery. No phone has paired with it yet. Range, endurance and the optional features are untested. This is a new combined role. Stock MeshCore separates the companion and repeater roles. Here one nRF52840 runs a restricted phone interface alongside MCRS forwarding on the same SX1262. No laptop is needed in the design once provisioned. The standard USB target remains the default.

**Administration is absent by default.** Use the plain ble feature for initial evaluation. [Admin build warnings and access guide](BLE-ADMIN.md) cover the additional authority and precautions. Never enter the local token in a chat, room or remote repeater console.

## Before considering a device

Read [the hardware handoff](P1-PRO.md) first. Confirm the exact board, pinout, power controls, 32 kHz crystal, S140 7.3.0 installation, application origin 0x27000, filesystem boundaries, physical recovery procedure and matching rollback image. A P1-Pro label alone proves none of these. Leave unit B unchanged. The USB terminal runs beside Bluetooth when `usb.console` is on. The GPS supply stays off. There is no Bluetooth update service or software bootloader entry. A working hardware reset and recovery path are essential. Do not replace a bootloader or SoftDevice to test this branch.

The BLE build never initializes writable LittleFS. Settings changed over USB or remotely therefore last only until the next reboot, and the reply says `Storage write failed: NotAvailable`. The optional ble-store build writes a separate journal. It needs an existing readable MCRS configuration, valid radio parameters and a nonempty remote password other than the factory default. Missing prerequisites leave the application idle. A stock node cannot be converted directly with this build. **The ordinary USB firmware can format flash on startup.** Follow the recovery and data-preservation checks before even considering it. Verify the effective regional radio configuration and forwarding policy separately. Use the same reviewed private MCRS_PROFILE for both builds because saved settings can be deltas. Generic defaults are unsuitable for Berkeley. Successful startup can cause radio traffic without phone activity.

## Offline build

Use separate builds for USB and BLE. Rust 1.100.0, thumbv7em-none-eabi, GNU nm and Python 3 were used for offline checks. Run from the repo root with Bash. The first test uses fixture defaults. For any hardware candidate set MCRS_PROFILE to an absolute private profile path before building. Keep logs, Cargo intermediates and binaries private. The passkey is embedded and recoverable. Use a distinct random six-digit passkey per device and keep it locally.

```bash
cargo test --locked -p mcrs-repeater --features companion --lib
cargo test --locked -p mcrs-repeater --features phone-radio,phone-admin --lib
cd platform/nrf52840
read -rs -p 'Local six-digit BLE passkey ' MCRS_BLE_PIN
export MCRS_BLE_PIN
cargo build --locked --release --no-default-features --features ble --bin mcrs-solar-p1-ble
unset MCRS_BLE_PIN
python3 ../../tools/check_p1_ble.py target/thumbv7em-none-eabi/release/mcrs-solar-p1-ble
cargo build --locked --release --bin mcrs-solar-p1
```

The checker examines the ELF layout and six interrupt vectors. It cannot prove SoftDevice runtime RAM requirements, boot, radio safety or device compatibility. No image conversion or flashing is performed.

## What the phone can do

[MeshCore companion wire reference](https://github.com/meshcore-dev/MeshCore/blob/a2921870ce519bc05db29e1a8aa6d717ba19624c/examples/companion_radio/MyMesh.cpp). The plain build reports protocol 8. Admin builds advertise 14 when the full device-info response fits, so clients can discover command 66. Both implement subsets. Verify the exact app version. The pinned [FerrixCore wrapper](https://github.com/navmad/FerrixCore/tree/6b3152f7700b2100fceb5f4cea8427c28747c100/vendor/nrf-softdevice) avoids conflicting interrupt definitions. Nordic S140 is still a separate binary.

- One phone, MeshCore-P1- followed by two public key bytes in hex. Nordic UART, one frame per write or notification. Subscribe and negotiate ATT MTU 247. Device info needs 83 and contact records need 151. A queued message larger than the connection limit requires reconnecting with a larger MTU. Oversized unsolicited updates can be dropped. Resync explicitly.
- Authenticated encrypted pairing with a 16-byte link key and a static passkey. A successful new pairing replaces the last bond. No assurance of LE Secure Connections or resistance to radio denial of service.
- Initialization, name, battery, forward-only time setting, basic statistics, path hash width and manual contact settings. The companion and repeater share one identity. A chat advert and a repeater advert may replace each other in other clients. Test this before using both roles.
- Up to 40 contacts. Contact synchronization, edits, removal, path reset, lookup, signed advert import, cached advert export and sharing. Auto-add requires manual mode off and a type mask. No automatic eviction. Manually entered records alone cannot supply a signed advert.
- Eight 128-bit channel slots, Public initially in slot zero, private channels and binary channel data. Public is readable and forgeable. Verify the slot and key after every restart before sending anything sensitive. Changing a key clears queued messages for that slot.
- Up to 158 UTF-8 bytes total across the sender name and channel text, up to 160 text bytes in ordinary direct messages. Packet size and path length can impose tighter limits. The USB sender has separate limits.
- Encrypted direct messaging to contacts, duplicate suppression, ACK reporting, path learning from matched replies and client-driven retries. Up to 16 pending receipts for 120 seconds. Matching local messages stop at the destination. Unmatched traffic still goes through forwarding policy.
- Status, telemetry requests, path discovery and route tracing. Traces use 1-, 2- or 4-byte hashes. Up to eight pending traces, with matching tag, auth value, path and exact hop count required for a result. Trace results are diagnostic and do not authenticate the route.
- With administration enabled and unlocked, remote login, binary and anonymous requests, remote text commands, room login and catch-up. Up to eight sessions with one pending request per peer, eight total. Room keepalives share one scheduler. Remote login to a repeater without keepalives is tracked locally for 30 minutes. Logout clears local state. The remote peer decides when its own login expires. See [Terp comparison](TERP.md).

### What a receipt means

A successful send command means local queue admission. A MeshCore acknowledgement is a short radio-level indication. It cannot establish durable storage, phone delivery or human reading. Channel messages have no individual receipts. The radio task receives while the phone is away. The 24-message inbox reserves four entries for direct traffic. New direct messages with no room are left unacknowledged. Bluetooth stack acceptance dequeues the message, so a disconnect during delivery can still lose it. Contact removal also removes queued direct messages from that peer.

### Optional build switches

Replace the feature list in the BLE command above. Keep all additions off initially.

| Features | Behavior |
| --- | --- |
| ble | RAM-only contacts, settings, inbox and bond. Reboot loses them. Radio configuration comes from MCRS. |
| ble,ble-store | Adds two alternating 16 KiB banks at 0xE5000 through 0xECFFF. Run the ELF checker with --store after the filename. |
| ble-admin | Optional command 66 and privileged requests. Requires a separate secret verifier. See [admin guide](BLE-ADMIN.md). |
| ble-admin,ble-radio | Allows temporary radio parameters and power changes after boot on 902–928 MHz. The entire nominal bandwidth must fit, and boot power is the ceiling. |
| ble-store,ble-admin,ble-radio | All three additions, with ble implied. Use --store for the checker. |

**Storage is opt-in and plaintext at rest**, including channel keys, pairing material and unread messages. S140 writes the inactive bank, checks readback and commits last. A torn save bearing the full journal magic can be reused. Foreign bytes, partial magic or read errors disable writes to both banks for that boot. A readable valid bank can still be used. Failed decoding or a different identity starts a clean in-memory companion. This does not relax repeater provisioning requirements. Do not erase unknown pages.

Pairing, channel, contact membership, names, flags and preference changes are polled every 30 seconds. Routes, positions, timestamps, message and cursor changes alone wait six hours after boot or the last save, then are checked every 30 minutes until dirty. Any save includes both classes. Four initial write credits replenish at one every three hours, up to four. Failed attempts consume credit. This limits continuous churn to eight attempts per day after the burst, or four total per day for message-only churn. With successful alternating saves that means four or two erases per bank per day respectively. Reboots refill credits and failed writes can repeatedly target one bank. These are scheduling bounds, not measured lifetime. A power cut may lose changes, restore removed contacts or replay already-read messages. A receipt confirms RAM acceptance. Firmware installation can overwrite the journal. The clock, cached adverts, pending requests, receipts and live sessions are volatile. Validate flash wear, stack space, watchdog timing and recovery on a sacrificial bench device before enabling storage outdoors.

Radio changes wait for the radio loop and are temporary even with storage enabled. A failed retune attempts rollback. Failure of rollback requests reboot. Unlocked admin commands can change selected live repeater settings until reboot. The range check is a hardware guard, not regulatory validation.

No unrestricted serial shell, reset, OTA update, private identity import/export, arbitrary signing, PIN change, raw injection, GPS configuration or scoped companion floods. No full stock command parity. These builds preserve the separate USB target.

## Verification and remaining bench work

Offline tests exercise corrupted messages, lost ACK and retry, learned direct routes, private text and binary frames, contact backpressure, registration and status against the MCRS repeater handler, interrupted snapshots, full inbox, room retry after restart and deferred retune failure. These use software peers and fixture data. They do not measure real RF, S140 scheduling, flash endurance or app compatibility.

After independent board and recovery verification and authorization for live testing, use one bench unit. Confirm boot stability, watchdog, wrong PIN rejection, correct pairing, service discovery, MTU, app initialization, battery and radio settings. Test disconnect, re-pair, full contact and message queues, two-byte paths, concurrent forwarding and private messages both ways against a known stock endpoint in isolation. Verify identity, settings and rollback. Measure current and phone range from indoors with the enclosure closed. Do not use the public mesh for load tests.

## Offline build record

The locked Rust 1.100.0 fixture runs used local copies of the pinned Git sources. Overlapping library suites passed 162 tests without companion features, 178 with companion, and 180 with phone-admin and phone-radio. Each suite skipped two tests. Five Python checks passed including independent MeshCore 2.3.25 decoding of CLI and trace fixtures. The management tests include two peers replying out of order, guest denial, authorized commands, replay rejection, logout, timeout, legacy text gating and exclusion of command replies from snapshots.

Both release ELF checks passed for the five vectors and memory layout. Plain BLE ended at 0xD5970 exclusive. The admin, storage and radio build ended at 0xDAAD0. The build rejected both a missing admin verifier and ble-radio without ble-admin. Repeat these checks with the exact profile you intend to use.
