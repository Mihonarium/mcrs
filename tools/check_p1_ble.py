"""Offline checks on a linked, unstripped Solar P1 BLE ELF. Requires GNU nm."""
import struct
import subprocess
import sys
from pathlib import Path


def check(ok, message):
    if not ok:
        raise SystemExit(message)


def verify(path, store=False, gps=False):
    flash_end = 0xC4000 if store else 0xD4000
    elf = path.read_bytes()
    check(elf[:6] == b"\x7fELF\x01\x01", "expected little-endian ELF32")
    machine, _, entry, offset = struct.unpack_from("<HIII", elf, 18)
    check(machine == 40, "expected ARM")
    stride, n = struct.unpack_from("<HH", elf, 42)
    vectors = None
    end = 0
    for i in range(n):
        kind, pos, va, pa, size, mem, flags, _ = struct.unpack_from(
            "<8I", elf, offset + stride * i
        )
        if kind != 1:
            continue
        if size:
            check(0x27000 <= pa <= pa + size <= flash_end, "outside application flash")
            check(pos + size <= len(elf), "truncated segment")
            end = max(end, pa + size)
        if flags & 2:
            check(0x20006000 <= va <= va + mem <= 0x20040000, "outside app RAM")
        if pa == 0x27000:
            check(size >= 256, "short vector table")
            vectors = struct.unpack_from("<64I", elf, pos)
    check(vectors and vectors[:2] == (0x20040000, entry), "bad boot vectors")
    symbols = {}
    for line in subprocess.check_output(["nm", str(path)], text=True).splitlines():
        parts = line.split()
        if len(parts) == 3:
            symbols[parts[2]] = int(parts[0], 16)
    irqs = [(4, "TWISPI1"), (6, "GPIOTE"), (7, "SAADC"),
                      (17, "RTC1"), (22, "EGU2_SWI2"), (39, "USBD")]
    if gps:
        irqs.append((2, "UARTE0"))
    for irq, name in irqs:
        handler = vectors[16 + irq]
        check(handler & 1 and handler != symbols["DefaultHandler"]
              and handler == symbols.get(name), f"wrong IRQ {irq} for {name}")
    print(f"Application ends at {end:#x} exclusive. {len(irqs)} IRQ vectors match.")


if __name__ == "__main__":
    verify(Path(sys.argv[1]), "--store" in sys.argv[2:], "--gps" in sys.argv[2:])
