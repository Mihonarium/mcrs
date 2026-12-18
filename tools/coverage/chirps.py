"""Conditional LoRa payload experiment, complex baseband, one sample per chip."""

import csv
import sys

import numpy as np

M = 128
B = 10
K = np.arange(M)


def chirp(x):
    x = x % M
    return np.exp(1j * np.pi * (x * x / M - x))


REF = chirp(K)


def book(r):
    d = (np.arange(16)[:, None] >> np.arange(4)) & 1
    a, b, c, e = d.T
    return np.column_stack(
        [a, b, c, e]
        + ([a ^ b ^ c ^ e] if r == 5 else [a ^ b ^ c, b ^ c ^ e, a ^ b ^ e, a ^ c ^ e])
    )


def encode(x, r):
    cw = book(r)[x]
    vals = np.stack(
        [
            cw[..., (i - np.arange(7) - 1) % 7, i] @ (1 << np.arange(6, -1, -1))
            for i in range(r)
        ],
        axis=-1,
    )
    return (1 + np.bitwise_xor.reduce(vals[..., None] >> np.arange(7), axis=-1)) % M


def lookup(r):
    allbits = (np.arange(1 << r)[:, None] >> np.arange(r)) & 1
    if r == 5:
        return np.arange(32) % 16
    dist = (allbits[:, None] != book(r)).sum(-1)
    return np.where(dist.min(-1) <= 1, dist.argmin(-1), -1)


def decode(bins, r):
    v = (bins - 1) % M
    v ^= v >> 1
    w = sum(
        ((v[..., i, None] >> (6 - (i - np.arange(7) - 1) % 7)) & 1) << i
        for i in range(r)
    )
    return lookup(r)[w]


def experiment(r, kind, sir, snr, seed, count):
    rng = np.random.default_rng(seed)
    x = rng.integers(16, size=(count, B, 7))
    y = rng.integers(16, size=x.shape)
    if kind in ("copy", "aligned", "offset", "byte"):
        y = x.copy()
        if kind == "byte":
            y[:, 0, :2] ^= 15
    bins = encode(x, r)
    target = REF[(K + bins[..., None]) % M].reshape(count, -1)
    n = target.shape[1]
    t = np.arange(n)
    delay = rng.uniform(0, M, (count, 1))
    df = rng.uniform(-0.005, 0.005, (count, 1)) * 910.525e3 / 62500
    if kind in ("aligned", "offset"):
        delay *= 0
    if kind == "aligned":
        df *= 0
    u = t - delay
    other = encode(y, r).reshape(count, -1)
    symbols = np.take_along_axis(other, np.floor(u / M).astype(int), axis=1)
    z = chirp(u + symbols) * np.exp(2j * np.pi * (df * t + rng.random((count, 1))))
    if kind.startswith("burst"):
        length = int(kind[5:])
        start = rng.integers(n - length + 1, size=(count, 1))
        z *= (t >= start) & (t < start + length)
    if kind == "noise":
        z *= 0
    a = (
        target
        + z * 10 ** (-sir / 20)
        + (rng.normal(size=z.shape) + 1j * rng.normal(size=z.shape))
        * 10 ** (-snr / 20)
        / np.sqrt(2)
    )
    est = np.abs(np.fft.fft(a.reshape(*bins.shape, M) * REF.conj(), axis=-1)).argmax(-1)
    return ((decode(est, r) == x).all(axis=(1, 2)).sum(), (est != bins).sum())


def check():
    for r in (5, 8):
        x = np.arange(112).reshape(16, 1, 7) % 16
        assert np.array_equal(decode(encode(x, r), r), x)
        code = book(r) @ (1 << np.arange(r))
        for bit in range(r):
            if r == 8:
                assert np.array_equal(lookup(r)[code ^ (1 << bit)], np.arange(16))
        assert experiment(r, "noise", 0, 60, 87, 4) == (4, 0)


if __name__ == "__main__":
    check()
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "rate",
            "kind",
            "sir",
            "snr",
            "trials",
            "recovered",
            "symbol_errors",
            "total_symbols",
        ]
    )
    for kind in [
        "noise",
        "random",
        "copy",
        "aligned",
        "offset",
        "byte",
        "burst32",
        "burst128",
        "burst256",
    ]:
        for snr in (3, -6):
            for sir in [0] if kind == "noise" else [-6, -3, 0, 1, 3, 6]:
                for r in (5, 8):
                    s, e = np.sum(
                        [
                            experiment(r, kind, sir, snr, 391000 + j, 32)
                            for j in range(16)
                        ],
                        axis=0,
                    )
                    w.writerow([r, kind, sir, snr, 512, s, e, 512 * r * B])
                    sys.stdout.flush()
