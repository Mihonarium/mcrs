"""Offline tests. Uses GNU objcopy, esptool and disposable RSA keys."""
import os
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory
import unittest

from cryptography.hazmat.primitives import serialization as fmt
from cryptography.hazmat.primitives.asymmetric import rsa

import sign_esp32s3 as sb


class Signing(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        tmp = TemporaryDirectory()
        cls.addClassCleanup(tmp.cleanup)
        root = Path(tmp.name)
        cls.key = root / "private.pem"
        cls.trusted = root / "public.pem"
        cls.other = root / "other.pem"
        for public in (cls.other, cls.trusted):
            private = rsa.generate_private_key(public_exponent=65537, key_size=3072)
            public.write_bytes(private.public_key().public_bytes(
                fmt.Encoding.PEM, fmt.PublicFormat.SubjectPublicKeyInfo))
        cls.key.write_bytes(private.private_bytes(
            fmt.Encoding.PEM, fmt.PrivateFormat.PKCS8, fmt.NoEncryption()))

        if os.environ.get("MCRS_TEST_ELF"):
            cls.elf = Path(os.environ["MCRS_TEST_ELF"])
        else:
            # Non-executable fixture, just a mapped app descriptor in a 32-bit ELF.
            cls.elf = root / "fixture.elf"
            (root / "desc").write_bytes(b"\x32\x54\xcd\xab" + bytes(44) + b"mcrs-esp32s3" + bytes(196))
            subprocess.run(["objcopy", "-I", "binary", "-O", "elf32-i386",
                            "--rename-section", ".data=.flash.appdesc,alloc,load,readonly,data,contents",
                            "--change-addresses", "0x3c000020", "desc", cls.elf], cwd=root, check=True)
            with cls.elf.open("r+b") as f:
                f.seek(18)
                f.write(b"\x5e\x00")  # EM_XTENSA
        cls.signed = root / "signed.bin"
        sb.package("heltec-v3", cls.elf, cls.key, cls.trusted, cls.signed)

    def test_signed_image(self):
        image = self.signed.read_bytes()
        self.assertEqual(len(image) % sb.PAGE, sb.SECTOR)
        self.assertEqual(image[-sb.SECTOR:-sb.SECTOR + 2], b"\xe7\x02")

    def test_reject_wrong_trust_anchor(self):
        out = self.signed.with_name("wrong.bin")
        with self.assertRaises(subprocess.CalledProcessError):
            sb.package("heltec-v3", self.elf, self.key, self.other, out)
        self.assertFalse(out.exists())

    def test_modified_image(self):
        image = bytearray(self.signed.read_bytes())
        image[200] ^= 1
        out = self.signed.with_name("modified.bin")
        out.write_bytes(image)
        with self.assertRaises(subprocess.CalledProcessError):
            sb.run("espsecure", "verify-signature", "--version", "2",
                   "--keyfile", self.trusted, out)

    def test_reject_bad_layout(self):
        image = self.signed.read_bytes()[:-sb.SECTOR]
        with self.assertRaisesRegex(ValueError, "padding"):
            sb.validate(image[:-1])
        with self.assertRaisesRegex(ValueError, "application image"):
            sb.validate(bytes(sb.PAGE))
        with self.assertRaisesRegex(ValueError, "OTA slot"):
            sb.validate(image.ljust(sb.slot_limit(), b"\x00"))


if __name__ == "__main__":
    unittest.main()
