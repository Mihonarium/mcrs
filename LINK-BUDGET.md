# SenseCAP Solar sensitivity and retry experiments

This is a simulator change only. The previous [Berkeley](BERKELEY.md) runs
fixed signal levels independently of configured radio power. They compared
relay algorithms at equal power. They cannot identify out-of-box performance.

## Model

See Seeed's [product page](https://www.seeedstudio.com/SenseCAP-Solar-Node-P1-Pro-for-Meshcore-p-6741.html)
for the supplied 2 dBi antenna and [Semtech](https://www.semtech.com/products/wireless-rf/lora-connect/sx1262)
for the radio. The [upstream target](https://github.com/meshcore-dev/MeshCore/blob/repeater-v1.19.0/variants/sensecap_solar/platformio.ini)
requests 22 dBm and boosted gain. The MCRS [Bay overlay](tools/congestion/bay.conf)
inherits 14 dBm and boosted gain from [defaults](profiles/defaults.conf).
Verify installed settings and actual radiated power separately.

Mean power in dBm equals transmitter setting plus both net antenna gains
minus path loss. Each roof assumes 2 dBi minus 1 dB feed and mismatch loss.
Indoor clients use 14 dBm and 0 dBi minus 10 dB per indoor endpoint, or
20 dB for the indoor sensitivity test. Raising only the rooftop TX setting
does not boost the uplink from a client.

The reference loss is 132.41 dB at 1 km, a sensitivity anchor taken from
Rademacher et al., Path Loss in Urban LoRa Networks. Their mobile-to-gateway
deployment in Bonn is not a rooftop survey of Berkeley. We retain the
previous exponent 3.2, terrain penalties and scatter, not the Bonn exponent.
Extra terrain penalties may double count clutter. The assumed threshold is
receiver noise minus 7.5 dB at SF7. Noise cases are −119, −115 and −109 dBm.
A fixed 2% loss parameter, hard demodulation threshold and synthetic
interference limit precision. No frequency, transmit power or defaults
are changed by this suite.

## Reproduction

Use BERKELEY.md dependencies, data and upstream checkout. Run from the repo root.

```sh
bash tools/rings/compare.sh "$MC" link-budget /tmp/berkeley > trials.csv
bash tools/rings/compare.sh "$MC" link-budget /tmp/berkeley --solar > solar_all.csv
python tools/coverage/link_summary.py trials.csv > exploratory_summary.csv
python tools/coverage/link_summary.py solar_all.csv > solar_summary.csv
```

The first suite uses 8, 24 and 40 homes with seeds 820–825. The second
uses 40 homes with seeds 901–912. Rows are keyed by size, case, seed,
pace and policy. default, quiet_rx, loud_rx and indoor use 14 dBm roofs.
high_tx, high_quiet, high_loud and high_indoor use 22 dBm roofs. cpp uses
the stock core fixture. All others use MCRS congestion off. compact
limits ciphertext to 32 bytes instead of 48. echo sends a fresh copy after
8–16 s only if the original sender did not receive a matching forward.
always repeats unconditionally. compact_echo combines the two. The retry
uses a fresh simulated packet identifier. A receiver's first copy counts
against the original deadline. Real clients may display duplicates.
The simulator assumes complete RX log visibility and no extra slot wait
for retries. A physical companion using --turn may wait another cycle.
The results do not include automatic synchronization or receiver-driven repair.

## Selected results

40 houses, 22 dBm roofs, −115 dBm noise, random starts over 200 seconds.
Each row pools 480 original messages across 12 layouts.

| Policy | Recipients | Everyone within 30 s | Summed TX seconds per original |
|---|---:|---:|---:|
| MCRS off | 81.97% | 62.92% | 7.29 |
| Always repeat | 87.92% | 71.46% | 13.28 |
| Echo retry | 94.15% | 71.46% | 8.41 |
| Compact | 88.49% | 69.58% | 6.08 |
| Compact and echo retry | 95.24% | 73.54% | 6.55 |

The existing channel.py options --compact 32 --retry implement this last
policy for short check-ins through an unscheduled stock USB companion.
Name and message together must fit 25 UTF-8 bytes. No truncation.
An echo confirms a repeat, not full delivery. Outcomes within a layout
are correlated. Field calibration should log TX power, RX gain, packet
length, RSSI, SNR, sent and missed packets in both directions, separately
for roof-to-roof and indoor-to-roof links.
