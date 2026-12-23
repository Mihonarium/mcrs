# What Terp contributes to the Berkeley work

Source comparison against [borrowcheckmate/terp at daa2c97](https://github.com/borrowcheckmate/terp/tree/daa2c9798b40d15b7070fd9fc4b18215e570c077). No head-to-head delivery measurement. Paths below are relative to that revision.

## Phone access

The Bluetooth transport in crates/terp-cli/src/bluetooth.rs runs on a computer. It talks to a companion or bootloader. Our [BLE target](BLUETOOTH.md) instead exposes the Nordic UART service to a phone. The CLI could be an independent client for a future bench check. Its update path would be inappropriate for first bring-up. The Terp nRF storage driver explicitly uses direct NVMC access and would require changes under S140. Its board list marks the P1 Pro untested.

## Recovery after a missed post

The most useful change is in crates/terp-repeater/src/app/room.rs and room/posts.rs. A second identity runs a room beside the relay. The room keeps 32 posts, allocates strictly increasing timestamps even after clock rollback, picks members in turn and advances a member cursor on confirmation. Direct timeouts are 4 seconds plus 2 seconds per hop including the last leg. Flood timeout is 12 seconds. Pushes defer to ordinary relay work. See crates/terp-repeater/tests/mesh/room/own.rs for restart coverage.

MCRS implements reception and an optional ble-room server. The [adapted server](repeater/src/app/phone_room.rs) uses [Terp’s license](repeater/src/app/phone_room/LICENSE). The room_members_catch_up_after_server_restart test exercises a post, a server checkpoint and restart, a second member joining, a lost ACK and confirmation of a duplicate retry. The regression room_retry_after_restart_confirms_without_redelivery uses Terp's signed-plain layout, changing attempt bits and a simulated lost ACK. It checks that a full mailbox leaves the cursor unchanged and a checkpointed retry gets a fresh ACK without a second inbox entry. This is an independent Rust fixture. No Terp executable was involved.

The room has a separate identity. The ordinary repeater and companion still share their default identity. A room alone is a poor way to distribute every message to 40 homes. A single post could demand 39 downlinks plus replies before counting relays. The promising combination is normal channel delivery followed by targeted retrieval for homes with gaps. Stock clients would need to join the room for its history. A channel post alone provides no per-house receipt.

## Congestion

Terp's crates/terp-repeater/src/app/busy.rs tracks sent, suppressed and heard airtime over six ten-second buckets. Its busy decision uses sent plus suppressed demand with separate entry and exit thresholds. That avoids immediately declaring success whenever the limiter stops traffic. The shared flooded-text quota in direct_limit.rs can also throttle a legitimate group rediscovering routes after a common outage.

Our [guard policy](CONGESTION.md) protects queue capacity and limits discovery. The [single-radio study](experiments/berkeley/Berkeley-Single-Radio/README.md) favored keeping one frequency over rapid hopping under the tested ordinary workload. It modeled indoor LoRa clients, whereas direct BLE access to the roof removes that LoRa leg only when the phone is in range. Terp's traffic tests do not rank these options on Berkeley terrain. Keep the fixed-frequency baseline. Test demand accounting separately from the shared quota and compare worst-house recovery after simultaneous restarts before adopting a default.
