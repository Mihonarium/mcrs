# Berkeley RF audit · 17 December 2026

Host experiments only. No transmissions, firmware changes or deployments. Treat each number as conditional on its scenario. The geographic inputs are real. No Berkeley spectrum traces, P1 reception measurements, installed antenna measurements or building survey were available.

## Reproduce

Use Mihonarium/mcrs b09af35c955f8d79df8086a0aaac7b53ff352a8a (later field branch, includes the Berkeley simulator), stock MeshCore repeater-v1.19.0 in MC, and this unpacked directory in D. Both paths should be absolute. berkeley.patch includes the earlier fallback changes for scoring. Use incremental.patch instead only if that fallback patch is already applied. See BERKELEY.md, TDMA.md, SIMULATION.md, LINK-BUDGET.md. Host used Rust 1.100.0, numpy 2.3.5, Pillow 13.0.0. Use the repository host dependencies including PyCryptodome.

```sh
git apply "$D/berkeley.patch"
bash tools/coverage/fetch_berkeley.sh "$D/map"
(cd "$D/map" && sha256sum -c "$D/data.sha256")
cargo test --locked -p mcrs-repeater --lib
python -m unittest discover -s tools/coverage
for name in results sensitivity fresh; do
    opt=()
    if test "$name" != results; then opt=("$name"); fi
    bash tools/rings/compare.sh "$MC" interference "$D/map" "$D/nice.csv" "${opt[@]}" > "$D/$name.csv" || exit 1
    python "$D/report.py" "$D/$name.csv" > "$D/$name-summary.csv"
done
python tools/coverage/chirps.py > "$D/chirps.csv"
python tools/coverage/preamble_probe.py > "$D/preamble.csv"
(cd "$D" && python paired.py > paired.txt)
```

Standard Rust suite 160 passed, 2 ignored. Python 59 passed. Bay instrumented host suite 157 passed, 2 ignored, 3 failures identical to the pre-patch comparison executable (156 passed). See baseline-tests and rusttests. The one-erasure, equal-path and startup-advert tests remain unresolved under that profile. No adjustment of assertions. All 1,840 comparison jobs completed. Checked both arms of first and last jobs of each CSV after reapplying cumulative patch. Waveform self-tests include encoding round trip, all single-bit flips for the extended code and clean FFT recovery.

## Reading the data

Each observation is one layout, one traffic schedule and one relay arm. off = MCRS baseline, cpp = stock C++ core in a host adapter. Both share synthetic client workload, one indoor client and one rooftop relay per home, 16-hop limit, 32-byte ciphertext, one retry after 8–16 s only if no relay echo. An echo gives no guarantee that every house received. One message per source. full = number reaching all other indoor clients by 30 s from submission, worst = minimum number received at any one client out of N−1, hits = delivered ordered pairs, none = originals reaching nobody else, ms = summed TX airtime across nodes including overlapping TX. errors is host-specific and not comparable across arms. Aggregated worst_pct averages each layout's minimum, total_s sums all TX seconds. The 20-layout paired bootstrap in paired.txt gives percentage-point differences with exploratory 95% percentile intervals. No correction for multiple tests or model error.

Quiet reuses the 20 qualifying 40-house seeds from nice.csv, spaced 30 s apart. Selection required own roof links and connected rooftop graph at bidirectional mean ≥ −116 dBm in the original 22 dBm model. Changing the power or slope may invalidate that qualification. Random uses 20 unfiltered fresh seeds 780100–780119 at each of 8, 24 and 40, starts uniform over 5N seconds. Both layout selection and traffic differ between groups. Housing-weighted distinct Census blocks, internal points, terrain tiles and dominant obstruction per BERKELEY.md. The same seed across sizes means related layouts. Matched seed does not guarantee identical later events after retransmission or path changes.

## Faults and radio assumptions

* 1bf1d5a86c4dd3e730dbdb3bf9e5e11af66c4db7 tools/sim.py grid and peak set 20 per thousand. 26b8ced2e7621ab30e8d7ec724c146be538ce0fa tools/coverage/houses.py inherited it. repeater/src/repeater/sim/mod.rs applies this Bernoulli-style draw after successful reception for each copy. No empirical basis. legacy retains it plus the independent global 2% probability of a −95 dBm burst per 250 ms slot. zero removes only the former. clean removes both. All three use the old 5 ms scan. New experiments default to no post-decode loss. Historical commands unchanged.
* scan uses 21 ms, rounding up the platform/peripherals/sx1262/src/lib.rs wait of nine 2.048 ms symbols plus 2 ms. Busy sampled at scan endpoints. No exact hardware CAD detection curve. Stock relay shim reads an instantaneous busy flag. Common client timing also matters. local adds generated interference, local5 restores 5 ms with that interference. sense8 raises the in-network sensing delay from 3 to 8 symbols separately. These are timing sensitivities.
* local generates six housing-weighted external sources shared between receivers. Independent exponential starts averaging 20 s apart per source, three 50–400 ms LoRa-like sources eligible for CAD at ≥ −120 dBm and three clustered 3–40 ms non-CAD sources. heavy quadruples the start rate. Distance-dependent power, 50 m minimum distance, fixed per-site scatter, no external terrain diffraction. Aggregate powers add in linear units. All source rates, durations, classes, effective powers and thresholds are hypotheses. No adjacent-channel filters, desensitization, traffic response or outage-dependent emitter behavior. indoor120/roof120 are mean fractions of trace time ≥ −120 dBm from local sources only. Zeros for legacy and zero are placeholders. MCRS_EXTERNAL accepts a replacement file of time_ms receiver_index total_external_mW CAD_flag, strictly increasing times per receiver, flag 0/1. Set zero to end a burst. Use background=0. Can replay synchronized calibrated traces when available.
* Main network uses 910.525 MHz, SF7, 62.5 kHz, 4/5, preamble 8. Configured MCRS Bay overlay inherits 14 dBm from profiles/defaults.conf. Stock Solar target requests 22. Equal power scenarios explicitly impose 22 at roofs or 14 in lower on both arms. Indoor TX 14. Roof net +1 dB from supplied 2 dBi minus assumed 1 dB. Indoor −10 per endpoint, walls adds another 10 each. No measured cable loss, antenna orientation, true heights, vegetation, building material or indoor geometry.
* 132.41 dB at 1 km from Bonn, with assumed exponent 3.2. slope substitutes Bonn's 1.58 for mesh links only. Neither fit is validated here. Changing slope pivots around 1 km, weakening the short links with smaller exponents. The minimum 25 m distance for own roof is especially uncertain. Single knife edge plus urban loss risks double-counting terrain. Heights 1.5/8 m. Shared site scatter 3 dB, pair SD sqrt(18), directional bias SD 2, slow reciprocal SD 3 per 30 s, fast SD 3 per transmission. static disables slow and fast variation. No real time series or frequency-selective fading.
* Nominal −115 dBm noise versus about −126 dBm thermal before receiver noise figure at room temperature. noise raises it to −109. SF7 gate −7.5 dB SNR, then separate interference gate without joint noise decoding. Six clean symbols, +6 dB acquisition, +1 dB holding, no erasure allowance, single demodulator and half-duplex. acq3, hold0 and hold3 vary one threshold in dB. A 5 ppm bound per oscillator cannot reach the BW/4 cutoff in this model. Separate ±30 ppm simulated clock drift. Millisecond network event grid. None of these hard thresholds is calibrated to the P1.
* In quiet MCRS, 767/800 legacy, 790 zero, 787 clean, 792 scan, 790 local, 792 heavy. The nonmonotonic differences reflect changing contention and small samples. At 40 random homes 669 local vs 688 stock, 320 MCRS lower vs 337 stock. Under local, 30 MCRS originals reached nobody, accounting for 1,170 of 1,946 missed pairs. Power and noise sensitivity dominate small variations in background here. Do not read these as installed fleet forecasts.

## Separate waveform experiments

One complex sample per chip, cyclic SF7 chirps, fractional delay uniform over one symbol, random phase, relative carrier offset uniform ±4552.625 Hz, complex Gaussian noise. Known desired timing and frequency, FFT hard decisions. 10 diagonal interleaver blocks of seven random nibbles (35 bytes), parity 4/5 or extended Hamming 4/8 with bounded-distance decoder, Gray mapping per gr-lora_sdr. Correct if all data recovered. Each condition uses 512 trials. No whitening step needed for already random data. random means a full-length unrelated overlapping waveform, copy repeats the data, byte flips the first byte, aligned fixes both offsets at zero, offset fixes only timing. Interferer wraps cyclically. burst32/128/256 gates an unrelated interferer for 0.512/2.048/4.096 ms at a random location. For 4/8 the coded body lasts 163.84 vs 102.4 ms, so the same fixed burst occupies a smaller fraction. No change recommended to stock profile.

Preamble probe tests persistence of the desired FFT bin over 4/6/8 consecutive symbols with known timing and carrier. Delay column adds uniform 0–1 symbol. This is a proxy, not detection probability. No AGC, RF filtering, true synchronization search, multipath, sync word, SFD, header, CRC or hardware decoder. These runs are separate diagnostics. Network CSVs still use the threshold model. Future calibration requires paired transmitted-frame logs and simultaneous passive traces at indoor and roof locations, including failed packets, quiet periods and busy intervals. Success-only RSSI would bias the result.

## Evidence

* [Hamming, Coding and Information Theory](https://openlibrary.org/works/OL1185124W/Coding_and_information_theory) for error correction concepts.
* [Afisiadis et al.](https://arxiv.org/abs/1905.11252) on misaligned LoRa interference and [coded frames](https://arxiv.org/abs/1911.10245).
* [EPFL gr-lora_sdr](https://github.com/tapparelj/gr-lora_sdr/tree/862746dd1cf635c9c8a4bfbaa2c3a0ec3a5306c9/lib) checked parity, diagonal mapping and Gray conversion.
* [Pham and Ehsan](https://www.mdpi.com/1424-8220/21/3/825) experimental capture and CAD limitations under other PHY settings.
* [Lauridsen et al.](https://vbn.aau.dk/ws/portalfiles/portal/249716101/ISM_band_interference.pdf) site variability in Denmark at 868 MHz. No transfer of occupancy rates to Berkeley.
* [Rademacher et al.](https://mc-lab.de/publications/2021-09-path-loss-in-urban-lora-networks/paper.pdf) Bonn path loss.
* [Semtech](https://www.semtech.com/products/wireless-rf/lora-connect/sx1262) and [Seeed](https://www.seeedstudio.com/SenseCAP-Solar-Node-P1-Pro-for-Meshcore-p-6741.html) component capabilities.
