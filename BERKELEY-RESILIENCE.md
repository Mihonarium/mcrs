# Berkeley resilience experiments

## Scope

Three passes with the actual MCRS Rust relay core and an upstream stock C++ MeshCore repeater-v1.19.0 host adapter (stock source a2921870ce519bc05db29e1a8aa6d717ba19624c). MCRS base b09af35c955f8d79df8086a0aaac7b53ff352a8a descends from Berkeley branch 8854b9c10cecfc540e305206750986e52c600ba4. All additions are host simulator/analysis tools, disabled by default. No firmware change or physical transmission. The test frames use synthetic group ciphertext and distinguish original messages from new retransmissions. A production client must supply a real message identity and authenticate matching payloads, bound retries, and consider duplicate UI display. Existing path identifiers can collide or be forged; they are hints of forwarding, not authenticated delivery acknowledgments.

See upstream BERKELEY.md, LINK-BUDGET.md, SIMULATION.md for canonical inputs. Census housing-weighted distinct blocks, actual terrain via Mapzen tiles, address proxies, 8/16/24/32/40 homes, one client and roof per home. All origins submit once at random over 5N seconds; each gets 30 seconds from original submission. 32-byte synthetic ciphertext, 16-hop cap, SF7/62.5 kHz/CR4/5 at 910.525 MHz, 22 dBm roof and 14 dBm client, -115 dBm noise, 10 dB indoor loss per endpoint, 21 ms MCRS CAD wait, no artificial independent loss. Stock uses an instantaneous CAD flag in the adapter and stock C++ relay logic, not a stock radio driver or handset. Do not use differences to estimate out-of-box firmware performance. Six geographically distributed synthetic interferers with shared time bursts and site-specific powers (RF audit model), not local measured traces. Joint uses 4x source-start rate and isolated shielded client. The PHY still uses approximate capture thresholds; separate waveform work from earlier is not integrated. Inputs matched across arms within each pass. Seeds fresh and nested across sizes; bootstrap clusters by seed to account for nesting. Uncertainty intervals cover finite layout draws only, not model error.

Scenarios: ordinary = standard 10 dB loss per indoor endpoint. Shielded adds iid discrete 0–8 dB per indoor endpoint, plus 18 dB to a uniformly selected client. Outage deletes all edges of a uniformly selected existing roof. Joint combines shielded loss, selected weak client's own roof unavailable, and heavy synthetic interference. Added wall loss attenuates external signals at indoor receivers too (CAD is conservatively disabled if aggregate drops below -120 dBm). This is a conditional stress test, not an estimate of earthquake damage frequency or real wall attenuation.

## Pass 1 — bounded repair using wire evidence

20 seeds 924100–924119 per size, four scenarios, six arms. stock_echo: C++ and one retry if no echo at random 8–16 s. stock_two/best_two: C++/Rust and one retry unless sender received two different immediate physical transmitters (simulation-only oracle from previous experiment). wire_two: Rust, same timer, use two distinct same-width relay hashes anywhere across decoded paths for this original. wire_three: same rule at 8–16 s and again at 18–22 s if combined evidence from all prior attempts still lacks two hashes. stock_three: same wire_three policy with stock core. No format change, new sequence for each simulated retry, all attempts retain original deadline. A single echoed path may include two distinct hashes even if only one transmitter was directly heard. Does not imply the entire network received. All tests use benign generated packets. At most two additional source transmissions per original.

## Pass 2 — outage-aware additional rooftop

20 fresh seeds 925200–925219 per size, three scenarios (ordinary, outage, joint). All original home links unchanged. Add one non-originating roof at one of 20 extra housing-weighted block candidates. Planning matrix uses only terrain, assumed mean bidirectional link budgets without sampled random scatter/fades, and a fixed additional 18 dB weak indoor attenuation. For each existing roof-loss scenario, remove that roof and add attenuation to the associated client. Compute widest bottleneck paths through surviving relays, to every other client, including direct client link. Clip margin to 0–18 dB above -128 dBm and maximize mean over all possible weak/cut homes; break ties on minimum. This models generic joint-risk before knowing which site fails. Planned and random roof use equal hardware budget and same wire_three source policy. Stock controls include standard echo, same wire_three, same selected extra roof and wire_three. Extra site links use scatter from expanded graph; original edge powers remain from unexpanded graph. Synthetic interference at original receivers is unchanged by extra roof; added roof uses sampled propagation from same six sources. Added roof permanently available (single-roof outages affect original roster only). Candidate availability, private permission, independent battery, relay elevation and installation are unknown. Actual housing addresses not used.

## Pass 3 — survey-informed additional rooftop

16 fresh seeds 926300–926315 per size, shielded and joint only. Same extra-roof cost. Generate a hypothetical pre-outage building-loss survey by adding independent Gaussian 6 dB standard deviation error to each simulated additional indoor loss. Infer site with greatest estimated loss, then among same candidate sites maximize its planned own-roof-outage margin, using generic score and worst as tie-breaks. Selection uses no actual evaluation outcomes, and no outage index. Assumes loss can be estimated before disaster. Survey performance is synthetic and will depend on actual measurement quality and candidate availability. Compare wire_three without extra roof, equal-cost random and generic plan, targeted roof, and stock three with/without same targeted roof. Raw CSV includes inferred index and actual weak index for checking survey quality.

## Reproduction

Run from the root of this experiment branch. Use Rust 1.100.0 (initial pass-1 compile used stable 1.100.1, selected rows reproduced on 1.100.0), Python 3.12, numpy 2.3.5, Pillow 13.0.0, PyCryptodome 4.8.0, meshcore 2.3.25, pyserial 3.5 and host C++ OpenSSL as in BERKELEY.md. Set absolute path `MC` to the stock source checkout and `D` to a local directory for generated data. Keep the results outside the repository.

```bash
REPO="$PWD"
mkdir -p "$D"
bash tools/coverage/fetch_berkeley.sh /tmp/berk
(cd /tmp/berk && sha256sum -c "$REPO/tools/coverage/berkeley-data.sha256")
export RUSTUP_TOOLCHAIN=1.100.0
unset WHY_TWO WHY_SCAN
cargo test --locked -p mcrs-repeater --lib
python -m unittest discover -s tools/coverage
bash tools/rings/compare.sh "$MC" path-repair /tmp/berk 924100 20 > "$D/runs.csv"
bash tools/rings/compare.sh "$MC" path-repair /tmp/berk 924100 20 stock_three > "$D/repair-stock.csv"
bash tools/rings/compare.sh "$MC" outage-siting /tmp/berk 925200 20 > "$D/placement.csv"
bash tools/rings/compare.sh "$MC" outage-siting /tmp/berk 925200 20 stock_three stock_planned > "$D/placement-stock.csv"
bash tools/rings/compare.sh "$MC" outage-siting /tmp/berk 926300 16 --survey stock_three wire_three random_roof planned_roof targeted_roof stock_targeted > "$D/survey.csv"
export COVERAGE_TOOLS="$PWD/tools/coverage"
cd "$D"
{ cat runs.csv; tail -n +2 repair-stock.csv; } >repair-all.csv
{ cat placement.csv; tail -n +2 placement-stock.csv; } >placement-all.csv
python "$COVERAGE_TOOLS/resilience_summary.py" repair-all.csv >repair-summary.txt
python "$COVERAGE_TOOLS/resilience_summary.py" placement-all.csv >placement-summary.txt
python "$COVERAGE_TOOLS/resilience_summary.py" survey.csv >survey-summary.txt
```

Input hashes matched the pinned public Census and terrain downloads. Standard Rust tests 161 passed, 2 ignored. Python suite 61 passed with host bridge. New tests verify equal-width distinct hash evidence, backup reachability under own-roof loss, and unchanged original external interference when adding a roof. Final formatted source reproduced first and last selected rows of passes 1 and 2 exactly. The earlier RF audit observed three pre-existing Bay-profile instrumented test failures. The ordinary suite passed.

## Reading results

Each row is one layout, scenario and firmware/policy arm. full = original messages received at every other indoor client by 30 s. worst = min across clients of successful receipts (out of N−1). hits counts successful recipient pairs (N*(N−1) opportunities per simulation). none = originals received by no other client. ms = summed sender airtime including overlaps. weak_received and weak_sent are respectively number delivered to weak site and number of other sites receiving its original by deadline. retries sums actual source retries. errors is implementation-specific and not comparable across C++ and Rust. drops counts source-queue drops. plan_mean/min are generic planned-site margin diagnostics (not performance metrics for all arms), candidate indexes relative to the 20 extra roofs or -1 without addition. inferred is optional survey's largest estimated loss. Aggregates average size/layout percentages equally; counts weight by source messages or recipient pairs. Paired bootstrap at seed level (exploratory intervals, no correction for multiple comparisons). No system-level result can establish Berkeley real-world reliability without calibration.

## Findings and decision

5,460 completed matched simulation runs (2,400 repair, 2,100 siting, 960 survey). Keep all changes optional. For the primary all-recipient metric, complete delivery remains poor under shielded-own-roof outage. For the previous best vs wire_three, ordinary missed recipient pairs 3,073 -> 2,076 (-32.4%) for +5.28% TX airtime; fully delivered 68.958 -> 69.496% (paired 95% interval -0.319 to +1.415 points). Shielded 3,751 -> 2,063 (-45.0%) for +11.27% airtime, full +1.735 points (0.688 to 2.815). Joint 7,310 -> 5,882 (-19.5%) for +10.27% airtime, full +0.598 points (0.044 to 1.219). The two-hash criterion closely matched the earlier two-transmitter oracle when limited to one additional attempt. Same new policy also improved stock; MCRS still lower on complete delivery with same retry. Do not claim a forwarding improvement specific to MCRS.

Generic placement with wire_three, compared to no extra roof in pass 2, yielded +2.898 complete points for random original roof outage (0.477 to 5.960), +3.56% TX. For joint, +1.792 points (-0.048 to 3.952), -374 missed recipient pairs, +3.37% TX. Relative to equal-cost random placement, joint +0.921 points (-1.919 to 3.733), inconclusive. Ordinary missed pairs 1,193 -> 1,274 after adding generic roof, despite increased full fraction. The extra roof incurs contention, and generic selection did not clearly beat random placement.

The noisy hypothetical survey identified the weak home in 124 of 160 scenario-layouts (77.5%; repeated target across shielded/joint). Joint full delivery increased from 22.281% generic to 25.656% targeted, paired +3.375 points (0.677 to 6.786), worst-house 23.447 -> 27.166%, weak-site received 26.755 -> 31.621%, with -0.20% TX and 4,217 -> 4,228 missed recipient pairs. Improvement concentrated in 24 homes (19.53 -> 32.81% complete), no clear 40-home gain (30.16 -> 29.84%); size-specific results can be obtained from the generated CSV. With roof up, targeted and generic indistinguishable. Stock using same targeted site and retry reached 27.219% full in joint. At 40 homes the targeted weak site still sent to only 12.5% of other homes on average. This indicates the weak client's uplink and local infrastructure redundancy are a major unresolved bottleneck. Additional general flooding cannot reliably fix disconnection. Investigate independently powered local access (backup roof or wired connection to an alternative relay) and targeted repair with actual receiver feedback and costed airtime, while continuing matched terrain/PHY testing. Physical validation remains missing.

## Earlier RF model and waveform experiments

The original host benchmark used an arbitrary 20-per-thousand post-demodulation drop rate and fixed-grid global interference. The newer studies explicitly set the independent drop rate to zero, use per-receiver aggregate external power and CAD events, and round the SX1262 driver's 20.432 ms CAD wait to 21 ms. Legacy modes retain the original settings for comparison. Stock's host adapter uses an instantaneous busy indication.

`MCRS_EXTERNAL` is an optional text file with rows `time_ms receiver_index power_mW cad_flag`, sorted strictly by time for each receiver. Use zero global background when supplying the file. The historical connected-layout screening chooses the first 20 qualifying synthetic layouts per size using the bidirectional -116 dBm threshold on client/own-roof links and a connected roof graph. It retains the old benchmark loss and channel settings solely as a reproduction control. No actual addresses or field traces are needed.

```sh
cd "$REPO"
bash tools/rings/compare.sh "$MC" connected-layouts /tmp/berk > "$D/connected.csv"
for mode in base sensitivity fresh; do
    opt=()
    if test "$mode" != base; then opt=("$mode"); fi
    bash tools/rings/compare.sh "$MC" interference /tmp/berk "$D/connected.csv" "${opt[@]}" > "$D/interference-$mode.csv"
done
python tools/coverage/chirps.py > "$D/chirps.csv"
python tools/coverage/preamble_probe.py > "$D/preamble.csv"
```

The waveform programs generate SF7 complex chirps with random timing, phase, carrier offset and noise, and test hard-decision dechirping, coding and interleaving. The payload experiment assumes known desired timing and carrier; the preamble experiment measures desired-bin persistence as a proxy for acquisition. Neither implements the complete SX1262 analog or synchronization chain. They remain separate diagnostics from the network simulator.
