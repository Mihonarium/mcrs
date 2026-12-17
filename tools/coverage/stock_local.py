"""Feed coordinator frames through the upstream host relay harness."""

import ctypes as c
import sys

from roof import seal
from tdma import HELLO, Codec, Record


def forwards(lib, frame):
    lib.init_relay.restype = c.c_void_p
    node = c.c_void_p(lib.init_relay(7, bytes(range(32))))
    air = (c.c_uint32 * 256)(*([260] * 256))
    out = c.create_string_buffer(256)
    q = c.c_int()
    for t in range(10000, 16000, 10):
        d = frame if t == 10100 else b""
        length = lib.step(node, c.c_uint64(t), air, d, len(d), out, 0, c.byref(q))
        if length:
            return True
    return False


if __name__ == "__main__":
    lib = c.CDLL(sys.argv[1])
    codec = Codec(bytes(range(32)), bytes(range(16)))
    flood = seal(codec.text, "A", "hello", 1234)
    control = codec.pack(Record(HELLO, 1, 1, 1, 0, 1, 0, 0, 0, 123, 0))
    for name, data, expected in [
        ("text", flood, True),
        ("repair", b"\x16\0" + flood[2:], False),
        ("control", control, False),
        ("group flood", b"\x19\0" + control[2:], True),
    ]:
        result = forwards(lib, data)
        print(name, "forwarded", result, flush=True)
        if result != expected:
            raise RuntimeError(name)
