"""Desired-bin persistence diagnostic. No actual SX1262 detector is claimed."""

import csv
import sys

import numpy as np
from chirps import REF, M, chirp


def probe(sir, snr, delay, kind, seed):
    rng = np.random.default_rng(seed)
    count = 128
    t = np.arange(8 * M)
    shift = delay * M + rng.uniform(0, M, (count, 1))
    u = t - shift
    df = rng.uniform(-4552.625, 4552.625, (count, 1)) / 62500
    bins = rng.integers(M, size=(count, 10))
    which = (
        0
        if kind == "preamble"
        else np.take_along_axis(bins, np.floor(u / M).astype(int), axis=1)
    )
    z = (
        (u >= 0)
        * chirp(u + which)
        * np.exp(2j * np.pi * (df * t + rng.random((count, 1))))
    )
    a = (
        REF[t % M]
        + z * 10 ** (-sir / 20)
        + (rng.normal(size=z.shape) + 1j * rng.normal(size=z.shape))
        * 10 ** (-snr / 20)
        / np.sqrt(2)
    )
    est = np.abs(np.fft.fft(a.reshape(count, 8, M) * REF.conj(), axis=-1)).argmax(-1)
    return np.array(
        [
            np.any(
                np.all(
                    np.lib.stride_tricks.sliding_window_view(est == 0, k, axis=1),
                    axis=-1,
                ),
                axis=1,
            ).sum()
            for k in [4, 6, 8]
        ]
    )


if __name__ == "__main__":
    w = csv.writer(sys.stdout)
    w.writerow(
        [
            "interferer",
            "sir",
            "snr",
            "delay_symbols_plus_uniform",
            "trials",
            "four",
            "six",
            "eight",
        ]
    )
    for kind in ["preamble", "payload"]:
        for sir in [-6, -3, 0, 3, 6]:
            for snr in [-6, 3]:
                for d in [0, 2, 4, 6, 8]:
                    w.writerow(
                        [
                            kind,
                            sir,
                            snr,
                            d,
                            1024,
                            *sum(
                                probe(sir, snr, d, kind, 415500 + j) for j in range(8)
                            ),
                        ]
                    )
