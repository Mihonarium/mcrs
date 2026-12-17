# Offline ESP32-S3 application signing

Use this experimental path only with a Heltec V3, V4 or Wireless Stick Lite V3
already provisioned for Espressif Secure Boot v2 with a compatible second-stage
bootloader, trusted RSA-3072 key and MCRS partition layout.

The ROM authenticates the bootloader and the bootloader authenticates the app.
This tool packages **only the app**. It never contacts a device, provisions
hardware, modifies a bootloader, enables flash encryption or changes eFuses.
The stock merged image has no such guarantee. The MCRS OTA uploader checks
image structure and checksum and delegates signature enforcement to the
provisioned bootloader at boot. A signed older version can still boot without
a separately configured anti-rollback policy. Test recovery on your hardware
before relying on it. See [Espressif's requirements and restrictions](https://docs.espressif.com/projects/esp-idf/en/stable/esp32s3/security/secure-boot-v2.html).

The Solar P1, RAK4631 and other nRF52840 builds use a different boot chain.
Their existing UF2 files cannot acquire on-device enforcement through this
tool or through release attestations. That requires a trusted verifying
bootloader with a protected key and a compatible update format.

## Build and sign

Use a reviewed checkout, the normal Xtensa toolchain, and an isolated Python
environment with `esptool==5.1.0`. Keep private keys outside the checkout and
CI. Supply a separately trusted public PEM matching the provisioned key.
The local signing backend takes an unencrypted RSA-3072 PEM. Use an isolated
signing environment. Avoid placing key material on a shared build host.

From the repository root, substituting your board and paths:

```sh
make heltec-v3-build
python3 tools/sign_esp32s3.py heltec-v3 \
    --key /secure/signing.pem --trusted /secure/trusted-public.pem \
    --output heltec-v3-signed.bin
python3 -m espsecure verify-signature --version 2 \
    --keyfile /secure/trusted-public.pem heltec-v3-signed.bin
```

The script reads the release ELF from the default board target directory.
It uses `esptool elf2image --secure-pad-v2` for 64 KiB page alignment, reserves
the 4 KiB signature sector inside both OTA slots, signs with `espsecure`, and
checks against the pinned public key before publishing. The destination must
be a new filename on a filesystem supporting hard links. RSA-PSS uses random
salt, so compare unsigned builds for reproducibility.

## Tests

Run `python3 tools/test_sign_esp32s3.py` in the same environment with GNU
objcopy installed. The disposable test keys and non-executable fixture stay
in a temporary directory. The suite checks layout, signature validity,
mismatched trust anchors and image mutation. To exercise a real release ELF,
set `MCRS_TEST_ELF` to the path of a Heltec V3 ELF for that command. No test
writes to hardware or proves a board is provisioned correctly.
