# Berkeley MeshCore · two SenseCAP solar nodes

Engineering handoff · 22 December 2026 · [Mihonarium/mcrs](https://github.com/Mihonarium/mcrs)

## Start here

See [BLUETOOTH.md](BLUETOOTH.md) for the later optional P1 companion experiment. The USB instructions below describe the earlier baseline.

This is a dated field plan. See [EXPERIMENTS.md](EXPERIMENTS.md) for the integrated patch and branch layout. For the first hardware test use the pinned clean baseline below. Never apply single-radio.patch again to this branch.

This plan assumes two devices believed to be Seeed SenseCAP Solar Node P1-Pro units in Berkeley, California. The SKU, revision, band, factory firmware and role of each are **unverified**. The owner wants resilient messaging during power and Internet outages. The immediate win is to prove a two-way link between two houses while preserving a recovery route. Start stock. Keep B untouched as a control while testing A. Avoid a firmware migration entirely if stock answers the immediate question.

Do local research, read-only identification, source review, offline builds and tests first. You may have Internet access. This document itself does not authorize flashing, erasing, sending messages or changing public infrastructure. Obtain the owner's go-ahead for the exact device and firmware before writing, and for live RF tests before transmitting. Give the owner the concise evidence and risks below. Keep credentials, precise locations, identifiers, config exports and raw logs private. Never ask for a private key in chat.

**Three things that could go wrong even with a valid UF2**

1. The repository targets Solar **P1**. The branch's [LIVE.md](https://github.com/Mihonarium/mcrs/blob/5cb46a20fb6963c21a0d8baa445fe2fa7b9a7499/LIVE.md) explicitly records no P1-Pro validation. Check the actual board, not just the enclosure or the name of a USB drive.
2. The application calls storage initialization on boot. In `platform/nrf52840/src/littlefs.rs`, the mount fallback can format unrecognized filesystem pages. A successful app-only update can therefore destroy settings and identity. Reinstalling stock may restore operation without restoring the original identity.
3. Default MCRS settings are UK frequency 869.618 MHz, repeat on and a publicly known password. Do not install a bare default build in Berkeley. A radio can transmit automatically at startup. A private chat key does not isolate the RF channel.

## 1 · Decide what can be tested with two devices

- Two stock **repeaters** can provide evidence of receiving each other's adverts or other management traffic. They do not by themselves give two people phone chat. A phone app normally needs a companion radio. Identify the installed role before assuming Bluetooth pairing should work.
- Two compatible **companions** at different houses can exchange ordinary MeshCore DMs. One companion plus one repeater can test discovery, management and some forwarding, but a second independently observed endpoint is needed to prove a relayed conversation.
- Two **MCRS repeaters with the USB controller** can each originate and display group text through an attached computer. This is the branch's two-device chat option. It needs two working USB hosts and cables, and local power for them in a blackout. The repeater can keep forwarding without a host. The controller is not an on-device inbox or Bluetooth phone app.
- With only A converted to MCRS and B a stock repeater, prioritize RF and rollback evidence. A third known-good companion is helpful but optional. Do not convert B merely to make a test pass.

## 2 · Resolve the hardware and rollback path

Consult these live sources before deciding what to write.

- [Seeed Solar Node MeshCore guide](https://wiki.seeedstudio.com/get_started_with_meshcore_solar_node/) includes board diagrams, controls, firmware choices, antenna setup and DFU. Follow its links for the exact factory variant if Meshtastic is installed. The official MeshCore flasher should be reached through Seeed or MeshCore's current link. Verify the destination before using it.
- [Bay Area repeater guide](https://bayareameshcore.com/repeater-setup/) and [companion guide](https://bayareameshcore.com/companion-setup/) for current regional settings. Coordination guidance is separate from regulatory authorization. Verify actual US hardware, allowed configuration, antenna and power independently.
- [Stock MeshCore source](https://github.com/meshcore-dev/MeshCore) and the release matching each installed device. The simulation reference version is not a factory-image recommendation.

### Work on one connected device at a time

1. Label units A and B, cables and antennas. Record carton SKU, band marking, visible PCB revision, existing firmware and role, bootloader version, USB VID/PID and port before and after any mode change. Photograph labels locally. Do not open a sealed unit just to guess pin mappings. Ask for a photo or operator help if physical identification is needed.
2. Fit the correct antenna before power. Check battery condition and charge using the vendor procedure. Use stable power and a known data cable directly connected to the computer. Disable computer sleep during writes. Avoid resetting or powering off during configuration or transmission. Close all serial users before changing modes. Do not allow a web flasher and local CLI to own the same port.
3. Inspect without changing settings. On Windows use Device Manager, File Explorer and PowerShell `Get-Volume` and `Get-PnpDevice -PresentOnly`. On Linux use `lsusb`, `ls -l /dev/serial/by-id/` and `lsblk -f`. Native Windows USB access is often simpler than passing a device through WSL as it re-enumerates. Building under WSL and inspecting USB in Windows is fine.
4. Export settings, radio parameters, contacts and identity using supported tools for the installed firmware, where available. Store separately per unit in encrypted local storage. If identity cannot be exported, say so explicitly. Never clone A's identity to B. Obtain the exact official restore application for A, source URL, version, checksum and documented recovery instructions *before* attempting MCRS. Record any limitations of restoring a cross-firmware install. Do not assume a copied CURRENT.UF2 is a complete or safe backup.
5. For a positively matched board, Seeed describes double-clicking **RST** to enter DFU. The disk may appear after 10–15 seconds as Xiao-Boot or Solar Node. Confirm this procedure for that board first. Inspect INFO_UF2.TXT if present and record its board ID, bootloader and SoftDevice information. A drive name or common nRF52840 family ID cannot establish the memory map. Verify that you can enter and leave DFU without writing and return to the working application using the vendor procedure.
6. Seeed's stock installation guide includes an erase step. **Do not run it as a diagnostic or routine precursor to this custom app.** If conversion or recovery requires erase, replacing the SoftDevice or bootloader, unlocking, SWD recovery, or an unknown image, stop and present that decision separately. Do not copy an erase UF2, raw BIN, combined image or generic XIAO firmware. No mass erase, automatic retries, OTA bootloader update or guessed pin shorting.

If bootloader mode is unavailable, the device is unstable, the right restore artifact is unavailable, a pin or memory range conflicts, or important unbacked data would be lost, keep stock and report the specific blocker. No-flash testing is useful.

## 3 · Establish a stock baseline

Read both devices' current settings. If already on MeshCore, use the local guide for the correct role. If a device is Meshtastic, the protocols do not interoperate. Test as shipped if both match, or plan a separate supported conversion after backup. Do not assume the two product listings ship identical bootloaders.

The Bay Area MeshCore guides checked on Dec 22 list **910.525 MHz, 62.5 kHz bandwidth, SF7, coding setting 5 (4/5)**. Recheck. The regional repeater guide lists two-byte path identifiers. Do not blindly copy public-infrastructure settings like a 100% duty setting, high hop limits or frequent adverts into this trial. Change default admin credentials locally, use pseudonyms, omit home coordinates and keep forwarding disabled where supported until deliberately commissioned. Do not publish test traffic, send requests to strangers or run load tests on public frequencies.

First observe received packets from known peers or public traffic using the installed firmware's supported UI. A quiet receiver is inconclusive. For strictly receive-only operation verify a real TX inhibit or use appropriate RF isolation. Disabling repeat and scheduled adverts alone does not guarantee silence. With approval, use only the owner's devices for sparse test messages, first at modest separation rather than side by side at full power, then at the two houses. A public relay can make an apparently direct test succeed. Check path/hop evidence separately.

## 4 · Source map and what was actually done

Start with a clean detached checkout. Avoid moving branch tips during testing.

```bash
git clone https://github.com/Mihonarium/mcrs.git
cd mcrs
git fetch origin --tags
git switch --detach 5cb46a20fb6963c21a0d8baa445fe2fa7b9a7499
git rev-parse HEAD
git status --short
git log --oneline --decorate --graph --all -45
git diff --stat origin/main...HEAD
```

The original Berkeley base was `8854b9c10cecfc540e305206750986e52c600ba4`. The [resilience snapshot](https://github.com/Mihonarium/mcrs/tree/5cb46a20fb6963c21a0d8baa445fe2fa7b9a7499) is four commits ahead. The [field controller](https://github.com/Mihonarium/mcrs/tree/b09af35c955f8d79df8086a0aaac7b53ff352a8a) is its parent. The final resilience commit primarily records host experiments. Compare both with current upstream before trusting either. Check the diff against the installed firmware's supported target.

| Branch at inspection | Short SHA | Relation to pinned resilience |
|---|---|---|
| `main` | `cb387e688` | Ancestor, 14 commits back |
| `repeater/boot-checkpoints` | `a91845c77` | Diverged, one unique commit |
| `repeater/radio-recovery` | `a15a63535` | Diverged, one unique commit |
| `repeater/radio-trial` | `dd2c6f1fa` | Diverged, one unique commit |
| `security/release-integrity` | `43d6ac7a7` | Diverged, one unique commit |
| `simulation/virtual-mesh` | `1bf1d5a86` | Ancestor, 13 commits back |
| `simulation/relay-timing` | `abfbc9fb5` | Ancestor, 12 commits back |
| `simulation/radio-capture` | `872ef37dd` | Ancestor, 11 commits back |
| `simulation/congestion-control` | `ccca1e7a8` | Ancestor, 10 commits back |
| `simulation/ring-scheduling` | `ff0e1ae7b` | Ancestor, 9 commits back |
| `simulation/coverage-reliability` | `afa4860b9` | Ancestor, 8 commits back |
| `simulation/roof-access` | `f4832d7a0` | Ancestor, 7 commits back |
| `simulation/mesh-tdma` | `e9c4699ad` | Ancestor, 6 commits back |
| `simulation/house-graphs` | `26b8ced2e` | Ancestor, 5 commits back |
| `simulation/berkeley` | `8854b9c10` | Ancestor, 4 commits back |
| `simulation/link-budget` | `382fbca9d` | Ancestor, 3 commits back |
| `simulation/joint-recovery` | `8e994c91d` | Ancestor, 2 commits back |
| `field/solar-controller` | `b09af35c9` | Ancestor, 1 commits back |
| `simulation/berkeley-resilience` | `5cb46a20f` | Pinned head |

Do not stack ancestor branches. For each diverged branch use `git log --left-right --cherry-pick HEAD...origin/repeater/radio-recovery` and `git diff HEAD...origin/repeater/radio-recovery` with the relevant branch. Check for equivalent code in HEAD. Separate branches cover SX1262 recovery/watchdog, trial radio settings, boot checkpoints and release/dependency checks. Their presence does not guarantee automatic rollback for this binary. Prior safety work included code and dependency review, host testing and malformed-packet investigations. No blanket security or physical resilience claim follows. Check the actual diffs, CI and remaining unsafe HAL, driver and bootloader dependencies.

Read `README.md`, `CONFIG.md`, `LIVE.md`, `JOINT.md`, `SIMULATION.md`, `CONGESTION.md`, `BERKELEY.md`, `LINK-BUDGET.md` and `BERKELEY-RESILIENCE.md`. Important distinctions follow.

- **Repeater** implements MeshCore forwarding. Look at relay timing, receive guards, deduplication, hop caps, congestion settings and optional USB roof functions. The host can request temporary standby on redundant roofs. It keeps first-hop group traffic, suppresses selected later group floods and expires without renewal. A one-byte channel hash can collide. Leave this off for a public test.
- **Host tools** in `tools/coverage` include USB group chat, zero-hop measurement, survey planning, direct check-ins and route history. Read `live.py`, `roof.py`, `survey.py`, `fleet.py`, `checkin.py`, `paths.py`. The last two are for companion contacts. A repeater serial port does not expose the same API. Keep one radio per site. Ignore dual-radio split and duplicate modes.
- **Simulator** includes actual Rust relay logic and a stock C++ host adapter, airtime, capture, fading and synthetic interference. Terrain and Census-weighted Berkeley draws are real inputs. Wall loss, radio behavior, placement and traffic remain assumptions. The old arbitrary 2% independent loss was removed in the later experiments. Waveform scripts are separate diagnostics. No field calibration or validated PHY. Stock uses an instantaneous busy indication versus MCRS's modeled 21 ms. Changing only the wait to 6 ms was not helpful. Do not shorten hardware CAD blindly.
- **Single-radio follow-up** is integrated on this experimental branch. The original archive was `Berkeley-Single-Radio.zip`, SHA-256 `3bf5df5acc6d397f5acb14c2f0edb73d23937a960099bcc95256b58481b0fcb9`. GitHub alone is sufficient for first bring-up. Only if this archive is locally supplied, inspect README.md and single-radio.patch. It is a separate patch against the pinned head. Use a separate worktree, run `git apply --check`, inspect and test. The reproduction script applies the patch itself. Do not apply twice. It includes an optional 121-byte name-plus-message limit, larger CLI buffer, overflow handling, stricter reply checking and host experiments. Base helper allows 57 UTF-8 bytes combined. Verify stack/RAM and serial limits separately. Recorded host tests were 162 Rust passes, 2 ignored and 66 Python passes with no board validation.
- **Incomplete work** includes persistent recipient mailboxes, definitive per-client group receipts, autonomous over-air time sync and single-radio hopping firmware. The mailbox discussion and initial simulator instrumentation did not yield a verified deliverable. No reason to expect a queued message to survive a power loss. Radio ACK, hearing an echo, delivery to a roof, storage by a client and a human reading text are different events.

## 5 · Hardware gate for the optional MCRS path

Inspect pinned `board/solar-p1.rs`, `platform/nrf52840/{Cargo.toml,build.rs,memory.x}`, `platform/nrf52840/src/{littlefs,lib}.rs`, `platform/peripherals/sx1262`, `profiles/defaults.conf`, `repeater/build.rs`, `Makefile` and `tools/nrf-uf2.py`. Compare the following with Seeed documentation and the known-good stock variant's board definition. Report each as matched, conflicting or unknown.

| Check | What the pinned code expects |
|---|---|
| Target | XIAO nRF52840 Plus, SX1262, external LF crystal, VDD DC/DC |
| SX1262 | NSS P0.04, reset P0.28, RX enable P0.05, DIO1 P0.03, BUSY P0.29, TCXO control 1.8 V |
| SPI | TWISPI1 pins P1.13, P1.14, P1.15 in source constructor order. Check exact SCK/MISO/MOSI assignment with the pinned HAL |
| Battery and UI | P0.31 ADC, P0.14 enable, P0.15 LED, P1.07 button. Confirm polarity and ADC scaling. Verify GPS and charging hardware interactions separately |
| Application | nRF52840 UF2 family 0xADA52840, application [0x27000, 0xED000), LittleFS [0xED000, 0xF4000), bootloader reservation [0xF4000, 0x100000) |
| RAM | [0x20006000, 0x20040000). Check vector table, initial stack and actual headroom |
| USB | MCRS application declares 2886:0059 and product MCRS SenseCAP Solar Node P1. These are application descriptors, not a test of factory board identity |

Do not try 0x26000 as a fallback. Verify bootloader, SoftDevice version and expected application origin independently with the correct stock image or its build/board definition. Identify settings and any additional reserved partitions. A GPS-equipped SKU does not imply that this code supports GPS. There is no evidence here of automatic rollback on failed boot.

## 6 · Build offline before touching a device

Use a clean tree and isolated build directory. Review repository scripts first. Use the repo-pinned Rust setup, the thumbv7em-none-eabi target, ARM GNU binutils including arm-none-eabi-objcopy, make and Python. Read toolchain files in both workspaces. For host regression reproduction the earlier run used Rust 1.100.0. Do not update locks silently. Retain clean source revision, compiler versions, build profile fingerprint and hashes.

```bash
cargo test --locked -p mcrs-repeater --lib
python3 -m venv .venv
. .venv/bin/activate
python -m pip install -r tools/coverage/requirements.txt numpy Pillow
python -m unittest discover -s tools/coverage
```

Use LIVE.md's MCRS_BRIDGE setup for virtual serial tests. Log tests skipped and failures. Host tests alone do not exercise the board.

**Candidate override for bench commissioning.** Compare with tools/congestion/bay.conf. Make a private file with restrictive permissions, outside the repository, in a path without spaces. Generate a different strong admin secret locally per device within the actual parser's length and character rules. Replace the placeholder before building. The secret will be present in local artifacts. Do not share the profile, UF2 or intermediates. The following is a candidate to verify, not a prevalidated receive-only build.

```ini
version=1
radio.frequency_hz=910525000
radio.bandwidth_hz=62500
radio.spreading_factor=7
radio.coding_rate=5
usb.console=true
repeat=off
advert.interval=0
flood.advert.interval=0
remote.password=REPLACE_LOCALLY
```

Before using this, confirm accepted keys and parsing in the pinned source, including repeat and both interval zeroes. Verify the **effective** generated defaults with a local test. Existing saved settings can override build defaults. If a strictly silent start is needed, use a verified transmit-inhibited test setup. Do not use any profile if the parser silently falls back, the admin password is unchanged or radio behavior is unknown.

```bash
# BUILD ONLY. Set BENCH_PROFILE to the verified absolute private path first.
test -n "${BENCH_PROFILE:-}" && test -f "$BENCH_PROFILE" || exit 1
make -n solar-p1-uf2 PROFILE="$BENCH_PROFILE"
make solar-p1-uf2 PROFILE="$BENCH_PROFILE"
arm-none-eabi-readelf -lW platform/nrf52840/target/thumbv7em-none-eabi/release/mcrs-solar-p1
arm-none-eabi-size -A platform/nrf52840/target/thumbv7em-none-eabi/release/mcrs-solar-p1
```

Check the ELF flash **load** addresses, RAM, vector table, filesystem boundaries and exact new file under dist/. Inspect the Makefile for any changed commands. Do not install a stale artifact, generic board file or raw BIN. Audit below uses the BIN and UF2 from this exact same build.

### Read-only image check

Save this block as verify_p1.py. Run it with explicit local file paths, never a device. It checks the exact format of the pinned packer, including vector plausibility and every byte of the application. It cannot verify physical compatibility, provenance, runtime behavior, radio legality or preservation of settings. The checker was tested against a synthetic valid fixture and ten corrupted variants. No real device was written.

```python
"""Read local files only. Usage: python verify_p1.py application.bin application.uf2"""
import hashlib
from pathlib import Path
import struct
import sys

def require(condition, reason):
    if not condition:
        raise SystemExit("STOP: " + reason)

def verify(binary, image):
    base, limit = 0x27000, 0xED000
    require(8 <= len(binary) <= limit - base, "binary size")
    stack, reset = struct.unpack_from("<II", binary)
    require(0x20006000 < stack <= 0x20040000 and stack % 8 == 0, "stack")
    require(reset & 1 and base <= (reset & ~1) < base + len(binary), "reset vector")
    count = (len(binary) + 255) // 256
    require(len(image) == count * 512, "UF2 length")
    for i in range(count):
        block = image[i*512:(i+1)*512]
        addr = base + i*256
        require(addr + 256 <= limit, "partition")
        expected = (0x0A324655, 0x9E5D5157, 0x2000, addr, 256, i, count, 0xADA52840)
        require(struct.unpack_from("<8I", block) == expected, f"block {i} header")
        require(struct.unpack_from("<I", block, 508)[0] == 0x0AB16F30, "end magic")
        require(block[32:288] == binary[256*i:256*i+256].ljust(256,b"\xff"), "payload")
        require(block[288:508] == bytes(220), "unexpected extension")
    print("Matches pinned P1 packer only. SHA256", hashlib.sha256(image).hexdigest())

if __name__ == "__main__":
    require(len(sys.argv)==3, "supply BIN and UF2 paths")
    verify(*(Path(p).read_bytes() for p in sys.argv[1:]))
```

## 7 · First write and rollback decision

Before any write present the owner with A's observed model and revision, evidence for the pin and memory match, bootloader recovery procedure, **what can and cannot be restored**, verified exact stock download and checksum, new image path and hash, profile and expected first boot. Keep secrets out of the report. If unresolved, stay stock.

If approved and the board documentation confirms application-only UF2 copying, disconnect B, ensure stable power and correct antenna, close serial software, enter A's verified DFU mode and confirm the disk belongs to A. Use the OS file manager to copy only the checked application UF2 once. Never accept a prompt to format the drive. Let the write and bootloader activity finish. Do not interrupt power, press reset during transfer, or repeatedly copy the file. Drive disappearance alone does not prove success.

After boot, check USB enumeration, serial output, version, stable operation, battery voltage plausibility, temperature, no repeated resets and no unexpected radio activity. Use the MCRS CLI only after positively identifying it. Check `get radio`, `get repeat`, `get advert.interval`, `get flood.advert.interval` and `get usb.console` against the pinned CLI. Verify the new password privately and keep USB enabled. The CLI is privileged and may echo. Do not dump `export config` into an agent transcript. Any radio changes need reboot and readback. Verify configuration persistence and repeat the no-write DFU entry/exit check when idle.

**If it fails:** stop writes. Record USB state and timing. A missing serial port could be disabled USB, power state, wrong cable, changed port, boot fault or a different firmware role. Wait for all write activity to finish. Use the proven physical DFU entry procedure. If DFU is present, match its identifiers again and use only the prearranged supported restore path with approval. If DFU is missing, try a known-good data cable and port and consult Seeed. Do not improvise bootloader repair. Preserve B. Stock restoration may itself require erasure or re-provisioning.

Only consider B after A has passed USB, reboot, RF, battery and recovery checks and the owner has accepted the rollback plan. Recheck B independently. Never reuse A's credentials or secret-bearing image.

## 8 · Two-house experiment

1. Establish a bench success in both directions first. Keep the same build, antenna orientation, settings and power when moving apart. Test from safe accessible window positions before considering any roof work. Compare several positions. Record placement and antenna height without exposing addresses.
2. For public network interoperability, begin with passive monitoring. If approved, send a small number of directed, non-sensitive messages between owned endpoints. Log the actual path and final received text. Do not use public channel chatter, wide flood adverts, high-rate surveys or bots as a test harness.
3. For two MCRS USB hosts on the same authorized radio configuration, generate one temporary random 16-byte group key locally, encode as 32 hex digits, transfer privately and protect file permissions. Close other serial clients. The examples below are for the **unpatched pinned branch**. Check `--help` on the local copy. Opening the controller changes temporary radio state. A private group on the public RF profile still shares airtime and may be relayed by others.
   
```bash
# One command per house, each with its own identified local port.
python tools/coverage/live.py "$PORT_A" --name H1 --site 1 --key channel.hex
python tools/coverage/live.py "$PORT_B" --name H2 --site 2 --key channel.hex
```

Use short numbered texts such as `/send A01 check water level` and a human reply quoting the number. Use `/quit` to exit. First measure without retry. Then separately compare `--retry` if authorized. Its single retry waits 8–16 seconds for an echo, which does not establish final receipt. Stock companions require compatible channel configuration. Do not assume a stock repeater can run these commands.

4. For a **direct roof-to-roof test**, inspect `tools/coverage/survey.py` first. Its probe uses a zero-hop direct frame. The recording helper requires the branch's USB commands on both units. This is a range test, distinct from a public mesh delivery test. Use only an authorized controlled setting. Start B's receiver first, then A, then reverse with fresh filenames. No concurrent live.py. No automatic transmission without explicit approval.

```bash
# House B, collection only. The firmware may still have independent TX behavior.
python tools/coverage/survey.py record "$PORT_B" --site 2 --seconds 300 --key channel.hex --log B-receive.jsonl
# House A, active. Three probes total, 60 s apart.
python tools/coverage/survey.py record "$PORT_A" --site 1 --seconds 210 --send 3 --interval 60 --key channel.hex --log A-send.jsonl
# After privately collecting both files on one host
python tools/coverage/survey.py merge A-send.jsonl B-receive.jsonl > A-to-B.csv
```

Three probes are a smoke test. Distinguish accepted queue entry, confirmed on-air TX, eligible listening window, successful decode, actual end-client text and returned acknowledgment. An unobserved interval is unknown. A repeater receiving a probe does not establish phone delivery. If the private direct path fails but public routing works, investigate terrain and siting before adding retries.

5. Log local pseudonyms, UTC, firmware hashes, power state, direction, sequence, UTF-8 bytes, sender result, observed path, RSSI/SNR, exact-text match, first-arrival delay, duplicates, reply and resets. Report A→B and B→A separately at 30 s and 5 min. Check whether failures cluster by source, direction, placement, length, weather, time or reboot. Separate lack of evidence from a confirmed failure. Do not infer guaranteed reliability from two nodes or a handful of successes.
6. After stable daytime operation, test normal overnight battery operation and morning recovery while the units are still accessible. Confirm reported battery voltage independently before relying on any low-voltage policy. Never deliberately deep-discharge or disconnect during a write. A two-house test cannot validate a 40-house network.

## 9 · Findings and next development work

The principal metric was a message received in full by **all other indoor clients** within 30 seconds. It is different from per-recipient probability. The 8, 16, 24, 32 and 40-house results pool small samples of simulated layouts. Do not present them as predictions for A and B.

- On one set of 25 ordinary layouts, three numbered fragments gave 7.9% complete delivery versus 41.95% with the same 114-byte message in one extended packet. The client model used simulator transmitter identifiers for this comparison. Longer USB messages need the separate patch. First bring-up should use short messages.
- On a different 25-layout set with wire-visible retry evidence, stock scored 33.14%, MCRS 33.71% and selective MCRS 34.76%. MCRS lost 5,813 recipient deliveries versus stock's 3,813. Selection lowered MCRS misses to 4,452 but sometimes hurt weak homes. An average can hide a stranded house.
- One radio switching every 10 seconds scored 31.49%. A control with only switching interruptions scored 31.70%. The simulation assumed shared timing and 50 ms interruptions. Keeping one fixed channel is the starting point. Removing outside interference alone did little. In the joint outage test restoring the weak site's failed roof raised selective complete delivery from 2.92% to 25%. No real backup hardware was measured.
- Earlier traces showed many losses when a flood started and stalled at just 1–4 relays. Diagnose source access, onward spread, destination access and acknowledgment path separately. The archived experiment contains the reproducible CSV data and assumptions. These separate experiments must not be combined into one trend.

**Future mailbox design, not installed.** Keep one durable message body with per-recipient states. Use full contact identity and a stable unique message ID. On reconnect let a client request missing records over an existing direct route. Commit the message locally before acknowledging. A lost receipt should result in idempotent redelivery. Track queued, sent/unconfirmed, client-confirmed and explicitly read independently. Never mark a roof echo as client receipt. Bound storage, expiry, polling and retry budgets. Keep per-person messages directed. For group alerts try a shared initial send and staggered directed repair. Verify that an apparent DM uses a route, because route discovery can still flood. Test crashes, lost replies, stale routes, partitions and power failure. Use stock contacts where possible and make extensions opt-in. Compare [Bluetooth Mesh Friendship](https://www.bluetooth.com/wp-content/uploads/Files/Specification/HTML/mshprt_v1-1-1_1761227399/MshPRT_v1.1.1/out/en/index-en.html), [Bundle Protocol](https://www.rfc-editor.org/rfc/rfc9171.html) and [NACK suppression](https://www.rfc-editor.org/rfc/rfc5401.html).

## Return to the owner

Report what you identified, what was actually tested, what was changed, the last known-good state, recovery instructions, remaining uncertainty and the next safest experiment. If the board cannot be matched, deliver your read-only findings and keep both working. A successful build is not a safe-to-flash verdict.

