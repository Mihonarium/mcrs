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

