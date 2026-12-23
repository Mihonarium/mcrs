"""One local command on an explicitly selected, previously paired bench unit.

Requires meshcore 2.3.25. Never sends a LoRa chat message. Running this tool
uses real Bluetooth. Use test_ble_admin.py for hardware-free checks.
"""
import argparse
import asyncio
import getpass
import logging
import re
import sys
import warnings


async def local_command(device, key, command, ask):
    # A public key comparison guards against selecting the wrong board.
    # The Bluetooth pairing is responsible for authenticating the connection.
    if not re.fullmatch("[0-9a-f]{64}", key) or device.self_info.get("public_key") != key:
        raise ValueError("Unexpected device")
    if (not command.isprintable() or len(command.encode()) > 243
            or command.split()[0:1] in ([], ["unlock"], ["lock"], ["more"])):
        raise ValueError("Invalid command")

    async def send(text):
        event = await device.commands.run_cli_command(text)
        answer = event.payload.get("text") if event else None
        if not isinstance(answer, str):
            raise RuntimeError("Missing reply")
        return answer

    if await send("lock") != "Locked":
        raise RuntimeError("Local administration unavailable")
    token = ask()
    if not re.fullmatch("[0-9a-f]{64}", token):
        raise ValueError("Invalid credential")
    try:
        if await send("unlock " + token) != "OK 120s":
            raise RuntimeError("Locked")
        page = await send(command)
        parts = []
        for _ in range(64):
            if not page.endswith("\n[more]"):
                return "".join(parts) + page
            parts.append(page[:-7])
            page = await send("more")
        raise RuntimeError("Too many pages")
    finally:
        await send("lock")


async def main(args):
    from meshcore import MeshCore

    logging.disable(logging.CRITICAL)
    if not sys.stdin.isatty():
        raise ValueError("Use an interactive terminal")
    warnings.simplefilter("error", getpass.GetPassWarning)
    device = await MeshCore.create_ble(address=args.address, auto_reconnect=False)
    if not device:
        raise ConnectionError("BLE connection failed")
    try:
        text = await local_command(device, args.key.lower(), args.command,
                                   lambda: getpass.getpass("Local admin token: "))
        print("".join(c if c.isprintable() or c == "\n" else "?" for c in text))
        if text.startswith(("Denied", "Locked")):
            raise SystemExit(1)
    finally:
        await device.disconnect()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--address", required=True)
    parser.add_argument("--key", required=True, help="Expected full public key in hex")
    parser.add_argument("command", help="One local command, e.g. 'get repeat'")
    try:
        asyncio.run(main(parser.parse_args()))
    except Exception:
        # Do not include exception strings or tracebacks from the BLE library.
        sys.exit("Local command failed. Check device, build, pairing and credential.")
