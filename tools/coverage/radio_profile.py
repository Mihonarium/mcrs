"""USB-only profile readback and guarded, persistent staging."""

import re

from roof import command


def profile(port):
    name, identity, *fields = command(port, "profile").split()
    if (
        name != "profile"
        or not re.fullmatch("[0-9a-f]{64}", identity)
        or len(fields) != 9
    ):
        raise ValueError("Unrecognized radio profile")
    return {
        "id": identity,
        **dict(
            zip(
                (
                    "hz",
                    "bw",
                    "cr",
                    "sf",
                    "tx",
                    "saved_sf",
                    "saved_tx",
                    "pending",
                    "repeat",
                ),
                map(int, fields),
                strict=True,
            )
        ),
    }


def apply(port, entry, write=False, rollback=False):
    current = profile(port)
    source = entry["before"]
    target = {**source, **entry["after"]}
    if rollback:
        source, target = target, source
    if current["pending"] or current != source:
        raise ValueError("Device or settings changed, or reboot required")
    sf, tx = target["sf"], target["tx"]
    if (
        type(sf) is not int
        or type(tx) is not int
        or sf not in (7, 8)
        or tx not in (14, 18, 22)
    ):
        raise ValueError("Unsupported target")
    if source == target:
        return "unchanged"
    if not write:
        return f"preview SF{sf} {tx} dBm"
    if command(port, f"tune {sf} {tx}") != "staged":
        raise RuntimeError("Profile rejected")
    if profile(port) != {**source, "saved_sf": sf, "saved_tx": tx, "pending": 1}:
        raise RuntimeError("Unexpected saved profile, inspect before reboot")
    return "staged and read back, reboot required"
