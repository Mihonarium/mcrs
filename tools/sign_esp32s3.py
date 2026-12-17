#!/usr/bin/env python3
"""Offline Secure Boot v2 application packaging for provisioned MCRS ESP32-S3s."""
import argparse
import csv
import os
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.hazmat.primitives.serialization import load_pem_public_key

ESP = Path(__file__).resolve().parents[1] / "platform" / "esp32"
FLASH_MB = {"heltec-v3": 8, "heltec-v4": 16, "heltec-wsl3": 8}
PAGE = 65536
SECTOR = 4096


def slot_limit():
    with (ESP / "partitions.csv").open() as f:
        slots = {row[2]: int(row[4], 0) for row in csv.reader(f, skipinitialspace=True)
                 if row and row[0] in ("ota_0", "ota_1")}
    return min(slots["ota_0"], slots["ota_1"])


def validate(image):
    if len(image) + SECTOR > slot_limit():
        raise ValueError("signed application would exceed an OTA slot")
    if len(image) < PAGE or len(image) % PAGE:
        raise ValueError("missing 64 KiB secure padding")
    # Same application descriptor check as OtaUpdate::verify_image.
    if (image[0] != 0xE9 or not 1 <= image[1] <= 16 or image[12:14] != b"\x09\x00"
            or image[32:36] != b"\x32\x54\xcd\xab"):
        raise ValueError("expected an ESP32-S3 application image")
    if image[80:112].split(b"\0", 1)[0] != b"mcrs-esp32s3":
        raise ValueError("expected the MCRS application descriptor")


def run(module, *args):
    subprocess.run([sys.executable, "-I", "-m", module, *args], check=True)


def package(board, elf, key, trusted, output):
    pub = load_pem_public_key(trusted.read_bytes())
    if not isinstance(pub, rsa.RSAPublicKey) or pub.key_size != 3072:
        raise ValueError("expected a trusted RSA-3072 public key")
    with TemporaryDirectory(dir=output.parent) as tmp:
        padded, signed = Path(tmp) / "app.bin", Path(tmp) / "signed.bin"
        run("esptool", "--chip", "esp32s3", "elf2image", "--flash-mode", "dio",
            "--flash-freq", "40m", "--flash-size", f"{FLASH_MB[board]}MB",
            "--secure-pad-v2", "-o", padded, elf.resolve())
        image = padded.read_bytes()
        validate(image)
        run("espsecure", "sign-data", "--version", "2", "--keyfile", key.resolve(),
            "--output", signed, padded)
        if signed.stat().st_size != len(image) + SECTOR:
            raise ValueError("unexpected signature sector size")
        run("espsecure", "verify-signature", "--version", "2",
            "--keyfile", trusted.resolve(), signed)
        # Publish only a verified file and never replace an existing destination.
        os.link(signed, output)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("board", choices=FLASH_MB)
    parser.add_argument("--key", type=Path, required=True, help="private signing key")
    parser.add_argument("--trusted", type=Path, required=True, help="pinned public key")
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    name = "mcrs-" + args.board.replace("-", "_")
    elf = ESP / "target" / "xtensa-esp32s3-none-elf" / "release" / name
    try:
        package(args.board, elf, args.key, args.trusted, args.output)
    except (ValueError, OSError, subprocess.CalledProcessError) as error:
        parser.error(str(error))


if __name__ == "__main__":
    main()
