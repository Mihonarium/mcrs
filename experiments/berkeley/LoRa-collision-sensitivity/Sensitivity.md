Use BASE.md for setup. Apply fallback.patch to the pinned source. From here with tools/coverage on PYTHONPATH and the stock adapter on LD_LIBRARY_PATH run

    python sensitivity.py "$EXE" /tmp/berk . >sensitivity.csv

20 layouts × 3 schedules × 3 reception rules. All run the MCRS off policy with a missing-echo retry. Every layout has 40 homes. quiet spaces starts 30 s apart, random distributes them over 200 s, rush over 10 s. Per-message deadline starts at submission. Relaxed uses 3 dB acquisition, 0 dB hold and one damaged payload symbol tolerated per block. Control uses 6/1/0. Strict uses 9/4/0. These are sensitivity probes, not measured hardware profiles. full counts originals delivered to every other indoor client out of 40. The included trace is the quiet control for seed 33100. MCRS_TX records ID, transmitter, start and end in milliseconds. MCRS_RX records transmitter, receiver, end, dBm and decoding outcome before independent 2% loss.
