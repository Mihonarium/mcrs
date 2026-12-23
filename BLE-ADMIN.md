# Optional Bluetooth management

**WARNING — leave ble-admin disabled on deployed roofs.** The plain Bluetooth build omits the local management handler and rejects privileged commands. Enabling it lets an authenticated client interrupt forwarding, change congestion policy and manage remote peers as this roof. Enabling ble-radio additionally allows temporary retuning. A wrong setting can isolate a house. Use the [bench and rollback checklist](BLUETOOTH.md) first.

## Which device receives a command?

- Command 66 is local to the BLE link and returns response 29. The local token belongs only here. Never send it as a direct message, login password or LoRa remote command. A mobile app may record console history. Use a trusted client without traffic logging.
- Remote CLI commands travel over LoRa to another contact. They require the destination's own authorization. Both legacy type 1 and explicit type 3 use the repeater's existing permission and timestamp checks. A remote change may persist on the other device. Local lock and reboot do not undo remote changes.
- Local BLE authorization lasts 120 seconds from successful unlock, with no sliding renewal. Explicit lock, disconnect or loss of notification subscription revokes access. Failed attempts incur a delay of 2 to 64 seconds across reconnects, reset on reboot. This is a bearer secret over paired Bluetooth. It does not protect against compromise of the phone or disclosure of the token.

## Build only on a trusted machine

Use the same private profile, board checks and separate six-digit pairing PIN as [the base build](BLUETOOTH.md). Generate a different random 32-byte secret per board in a password manager, represented as 64 lowercase hex characters. Store it privately. Use Bash in platform/nrf52840. The build receives the SHA-256 digest of the ASCII token. Keep the firmware private because the BLE PIN is still embedded.

```bash
(
  set -eu
  set +x
  read -rsp 'Six-digit pairing PIN ' MCRS_BLE_PIN
  export MCRS_BLE_PIN
  MCRS_BLE_ADMIN_SHA256=$(python3 - <<'PY'
import getpass, hashlib, re, warnings
warnings.simplefilter("error", getpass.GetPassWarning)
token = getpass.getpass("Separate random admin token: ")
if not re.fullmatch("[0-9a-f]{64}", token):
    raise SystemExit("Invalid token format")
print(hashlib.sha256(token.encode("ascii")).hexdigest())
PY
  )
  export MCRS_BLE_ADMIN_SHA256
  cargo build --locked --profile ble --no-default-features --features ble-admin --bin mcrs-solar-p1-ble
  python3 ../../tools/check_p1_ble.py target/thumbv7em-none-eabi/ble/mcrs-solar-p1-ble
)
```

The build warns whenever admin is enabled. A missing or malformed verifier stops compilation. The radio feature requires explicit ble-admin too. Neither flash storage nor radio changes are enabled by the command above. To remove local administration, use a verified plain build through an independently tested recovery path. The token cannot be rotated via BLE.

## Offline check and future bench client

Run the mock tests from the repository root without Bluetooth.

```bash
python3 -B -m unittest discover -s tools -p test_ble_admin.py
```

Only after live testing is authorized, use [the client](tools/ble_admin.py) on a previously paired, verified device with Python meshcore 2.3.25. The following command uses real Bluetooth. The helper checks the full public key to catch selection errors, requests a locked session, prompts privately, runs one local command, then attempts to lock and disconnect. A reported public key alone cannot authenticate a device.

```bash
python3 tools/ble_admin.py --address "$BLE_ADDRESS" --key "$EXPECTED_PUBLIC_KEY" 'get repeat'
```

The local wire sequence is command 66 followed by UTF-8 text. Send `unlock <token>` on that same local connection, require `OK 120s`, then issue commands. Use `more` for replies ending in a newline and `[more]`. Finish with `lock`. No carriage return or trailing zero. Negotiate MTU 247. The admin addition is specific to this firmware. Stock apps may lack a local console or a way to unlock it.

| Local controls | Commands |
| --- | --- |
| Diagnostics | board, version, status, neighbors, radio, clock, identity, lowvoltage |
| Read settings | get repeat, get name, get public.key, get freq, get tx, get dutycycle, get congestion.stats, get congestion.timing |
| Temporary relay controls | set repeat on/off, set congestion guard/off, set loop.detect minimal/moderate/strict/off, set multi.acks on/off, set flood.defer on/off |
| Temporary settings | set name, set flood.max.unscoped, set flood.max.advert, set path.hash.mode, set tier, set advert.interval, set flood.advert.interval, set sensor.interval |

See [the exact allowlist](repeater/src/app/phone_admin.rs). Local setters change runtime repeater state until reboot, even with ble-store. The chat name and path preferences are separate. The command 66 allowlist cannot export credentials, change identity, erase storage, invoke OTA or reboot locally. With ble-room it also permits room status and room advert.

## Separate bench service

**Do not enable ble-service on a field unit.** It adds privileged operations outside command 66. A paired client with an active unlock can export the shared repeater private key, sign up to 8 KiB, inject radio frames through the scheduler, reboot and reset companion state. A copied key remains usable after lock or reboot. Use a disposable identity. Never publish a firmware image or record the BLE session.

Import accepts a 64-byte expanded identity for the companion until reboot. It clears chat state and is unavailable in ble-store builds. The repeater retains its original identity. Reset restores boot identity and chat defaults without erasing repeater configuration, room history, old snapshots or the bond. A six-digit PIN change is permitted once per boot, forgets the current bond and disconnects. The compiled PIN returns on reboot. A reboot does not force unsaved data to flash.

## Boundaries

The lock also blocks login (including rooms), explicit remote CLI traffic, generic binary and anonymous requests, radio writes and normal texts addressed to known repeater contacts or destinations managed since boot. Some stock repeaters interpret ordinary direct messages as commands. The managed destination list is volatile, contact types are editable and remote sessions may outlive a restart. **Do not give the chat identity standing admin rights on other repeaters.** Use separate management identities for high-trust roles. The BLE lock does not disable the existing LoRa management interface.

The radio and phone roles share one identity. A legacy type 1 command and reply are ambiguous. A pending command reserves one peer's next compatible response until timeout. Avoid simultaneous reciprocal administration. CLI replies are excluded from new inbox snapshots and discarded on reconnect. Old snapshots can still contain previous data. A scheduled operation can finish after locking. Pairing still grants ordinary chat, channel, clock and contact access.

The optional management builds and physical phone UI remain unverified. No flashing is part of these instructions.
