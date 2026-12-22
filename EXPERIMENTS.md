# Berkeley field and simulation branch

**Experimental source, not a validated firmware release.** Start with [P1-PRO.md](P1-PRO.md) for identification, recovery and first-boot risks. Use the pinned pre-experiment revision for initial evaluation. Keep the second unit stock. Do not flash both at once. No physical test is implied by this branch.

## What is here

- Base 5cb46a20fb6963c21a0d8baa445fe2fa7b9a7499 from simulation/berkeley-resilience. See [the branch map](P1-PRO.md#4--source-map-and-what-was-actually-done) for the separate boot, radio recovery, trial and release branches. They are independent review candidates, not merged here.
- The [single-radio study](experiments/berkeley/Berkeley-Single-Radio/README.md) patch is already applied in this tree. The USB sender supports opt-in --long-text, with firmware-side line limits changed. The direct check-in helper has --require-reply with --replies. Review RAM and CLI behavior before hardware use. The host simulated frequency changes, multipart delivery, directed-coverage standby and conditional loss. None of these simulations enables autonomous hopping, clock sync or automatic group receipts in production.
- [Archived studies](experiments/berkeley) contain synthetic inputs or output tables, scripts, original historical patches and notes from the December experiments. Follow each study's own base revision in a fresh worktree. They overlap. Do not stack historical patches. Raw trace dumps, local logs, binaries, keys and downloaded Census and tile caches are excluded. Regenerate traces using the scripts. The unsafe diagnostics CSV is historical compiler output, not a security guarantee.
- [Read-only image checker](tools/verify_p1.py) checks an application BIN against the specific pinned P1 UF2 packer. It cannot establish that the actual P1-Pro revision is supported.
- [Mailbox notes](experiments/berkeley/mailbox/README.md) distinguish unfinished research from implemented functionality.

## Reproduction

Run the normal tests from [LIVE.md](LIVE.md). For the single-radio study, export MC and GEO per its README. From this checkout, use a fresh sibling worktree so the script can apply its own patch once.

```bash
script="$PWD/experiments/berkeley/Berkeley-Single-Radio/reproduce.sh"
git worktree add --detach ../mcrs-reproduce 5cb46a20fb6963c21a0d8baa445fe2fa7b9a7499
(cd ../mcrs-reproduce && bash "$script")
```

## Two-house trial

Use one independent indoor MeshCore companion per person testing and one sealed solar repeater per house. The companion connects to the phone by Bluetooth and exchanges LoRa packets with the network. No permanent roof USB connection is required for normal repeating. The USB controller and its measurement commands *do* require a host. Test those on the bench while dry. Keep the same region and modem profile. A private group on a public frequency is not RF isolation.

First compare the two indoor endpoints, then add roof A only, B only, and both. For each condition record endpoint text, acknowledgments, path and timing in both directions. Other public repeaters may still assist. Avoid declaring direct coverage without path evidence. A third test receiver can supply independent observations, but will not decode every collision. Keep private logs out of git.
