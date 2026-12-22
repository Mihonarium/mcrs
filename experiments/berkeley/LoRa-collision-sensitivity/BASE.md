# Well-connected Berkeley layouts

December 17, 2026. Base field/solar-controller commit b09af35c955f8d79df8086a0aaac7b53ff352a8a. Apply fallback.patch from the previous experiment. See BERKELEY.md and LINK-BUDGET.md for inputs and model assumptions. Fresh seed range starts at 33100, independent of the previous trial. Take the first 20 qualifying layouts per size (8, 24, 40), requiring every client-to-own-roof link and a connected roof-to-roof graph with bidirectional mean RSSI at least -116 dBm (6.5 dB above assumed SF7 demodulation threshold at -115 dBm noise). This permits bridge nodes and does not ensure single-roof outage tolerance.

Same housing weights, terrain, nominal power, indoor loss and simulated radio model as previous trial. The selection does not inspect test outcomes. Each layout sends one 32-byte ciphertext per home, with no retry or one randomized missing-echo retry 8–16 s later. Stock is the actual upstream C++ relay core with host RF shim. 540 trials total. Three traffic windows: all starts uniform at random over 10 seconds; uniform over 5N seconds; imposed 30-second spacing. Each message's 30 s deadline starts at its own submission, and delayed starts in the quiet case are excluded from message latency. Stock hop limit 16. Same matched layouts and air seed for each treatment, with timing changing across traffic conditions.

The "full_roof" count additionally credits any reception at the recipient's roof within 29.5 s (assumes 0.5 s reliable local connection). This is a model bound. No real measurement or transmissions.

For reproduction use an existing instrumented executable and LD_LIBRARY_PATH pointing to upstream C++ host adapter built according to tools/rings/compare.sh; run from repo root after applying fallback.patch.

```sh
PYTHONPATH=tools/coverage python nice.py "$EXE" /tmp/berk > nice.csv
```

CSV includes per-layout counts and summed TX airtime. full is number of messages reaching all other homes by 30 s. worst is number of messages received by least successful house by 30 s. hits counts all intended recipient deliveries by 30 s. none: messages reaching no other indoor client. ms: summed transmitter airtime. full_roof adds wired roof reception. The stock fixture lacks matching firmware packet-error instrumentation. These are simulation outcomes, not hardware predictions.
