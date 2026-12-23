# Solar P1 Bluetooth experiment

**Source for bench evaluation only. No phone pairing or hardware testing yet.** This is a new combined role. Stock MeshCore separates the companion and repeater roles. Here one nRF52840 runs a restricted phone interface alongside MCRS forwarding on the same SX1262. No laptop is needed in the design once provisioned. The standard USB target remains the default.

## Before considering a device

Read [the hardware handoff](P1-PRO.md) first. Confirm the exact board, pinout, power controls, 32 kHz crystal, S140 7.3.0 installation, application origin 0x27000, filesystem boundaries, physical recovery procedure and matching rollback image. A P1-Pro label alone proves none of these. Leave unit B unchanged. This experiment has no USB console, Bluetooth update service or software bootloader entry. A working hardware reset and recovery path are essential. Do not replace a bootloader or SoftDevice to test this branch.

The BLE build deliberately never initializes writable LittleFS. It needs an existing readable MCRS configuration, valid radio parameters and a nonempty remote password other than the factory default. Missing prerequisites leave the application idle. A stock node cannot be converted directly with this build. **The ordinary USB firmware can format flash on startup.** Follow the recovery and data-preservation checks before even considering it. Verify the effective regional radio configuration and forwarding policy separately. Use the same reviewed private MCRS_PROFILE for both builds because saved settings can be deltas. Generic defaults are unsuitable for Berkeley. Successful startup can cause radio traffic without phone activity.

## Offline build

Use separate builds for USB and BLE. Rust 1.100.0, thumbv7em-none-eabi, GNU nm and Python 3 were used for offline checks. Run from the repo root with Bash. The first test uses fixture defaults. For any hardware candidate set MCRS_PROFILE to an absolute private profile path before building. Keep logs, Cargo intermediates and binaries private. The passkey is embedded and recoverable. Use a distinct random six-digit passkey per device and keep it locally.

```bash
cargo test --locked -p mcrs-repeater --features companion --lib
cd platform/nrf52840
read -rs -p 'Local six-digit BLE passkey ' MCRS_BLE_PIN
export MCRS_BLE_PIN
cargo build --locked --release --no-default-features --features ble --bin mcrs-solar-p1-ble
unset MCRS_BLE_PIN
python3 ../../tools/check_p1_ble.py target/thumbv7em-none-eabi/release/mcrs-solar-p1-ble
cargo build --locked --release --bin mcrs-solar-p1
```

The checker examines the ELF layout and five interrupt vectors. It cannot prove SoftDevice runtime RAM requirements, boot, radio safety or device compatibility. No image conversion or flashing is performed.

## Scope

- The advertising name starts with MeshCore-P1- and ends with two public key bytes in hex. One phone at a time. Nordic UART Service, one raw companion command per RX write, one response per TX notification. Enable notifications and negotiate ATT MTU 247 where supported. The device-info response alone requires MTU 83. Larger messages need more. A too-large pending message blocks further reads until a larger MTU is available.
- Requires authenticated encrypted pairing with a 16-byte link key. No saved bonds. Expect to pair again after disconnect. A static PIN and legacy pairing have limitations. No claim of secure connections mode or protection from radio denial of service. No BLE admin shell, identity export or radio settings writes.
- Device query, app start, empty contact sync, clock read and forward-only adjustment, battery voltage, Public channel lookup, plain Public channel send, waiting notifications and inbox sync. No private channels, DMs, contact management, app provisioning or reliable delivery receipts. Public traffic is readable and forgeable by others. Do not put private information in it.
- Up to 121 UTF-8 bytes for sender name and outgoing text combined. Send success means locally queued. The eight-entry RAM inbox drops the oldest queued sample on overflow. One additional pending message is retained until the stack accepts its notification. A disconnect after acceptance can still lose it. Reboot clears the inbox. This is unsuitable as a durable mailbox.
- The BLE dependency is the [patched Embassy wrapper in FerrixCore](https://github.com/navmad/FerrixCore/tree/6b3152f7700b2100fceb5f4cea8427c28747c100/vendor/nrf-softdevice). The crates.io version pulled in a conflicting interrupt table. The wrapper also handles stale disconnect events. Nordic S140 is a separate binary. BLE uses its RNG API and interrupt handling. USB, die temperature and writable storage are omitted in this build.
- Wire reference [MeshCore companion source](https://github.com/meshcore-dev/MeshCore/blob/a2921870ce519bc05db29e1a8aa6d717ba19624c/examples/companion_radio/MyMesh.cpp). The app may require additional commands. Check its actual behavior before relying on this.

## First physical checks still outstanding

After independent board and recovery verification and permission for live tests, use one bench unit. Check boot stability and watchdog, wrong PIN rejection, correct pairing, service discovery, MTU, app initialization, battery and exact radio settings. Check disconnect and reconnect, repeated pairing, messages arriving while disconnected, two-byte paths and simultaneous relay traffic against a known good endpoint in an isolated test environment. Measure current draw, low-voltage recovery and phone range with the enclosure closed. Confirm USB firmware rollback and preserved identity before considering outdoor use. Do not use the public mesh for load tests.

## Offline evidence for this revision

The companion-enabled repeater library suite passed 165 tests with two ignored. The session test covers phone initialization, malformed commands, admission to the radio queue, both message response versions, path width and failed-notification retry. A separate Python meshcore 2.3.25 MessageReader decoded the Rust test's emitted frames, including `P1: test` at 3 dB with both one- and two-byte paths. The independent Public packet vector caught a channel hash error during development. Only the original 16 key bytes enter the channel hash.

With Rust 1.100.0 and fixture settings, the BLE release ELF ended at 0xCBB68 exclusive, below the 0xED000 filesystem boundary. The interrupt checker passed. These are offline checks using local source copies of the pinned Git dependencies and locked Cargo resolution. Different profiles and revision strings can change image size. No test passkey, image, device config or live data is committed.
