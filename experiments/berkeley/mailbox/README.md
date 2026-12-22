# Pending work on recipient mailboxes

The original in-progress simulator edits were not in the saved single-radio archive. trace.patch reconstructs the preliminary hooks against this experimental tree. It was checked for clean application only. It has not been compiled or benchmarked. Review before use. Do not apply to the clean first-boot baseline.

The simulator-only MCRS_MAIL switch prints short simulated addresses, accepts bounded two-byte-hop direct group test frames and labels transit observations. The group test envelope is a forwarding surrogate, not an authenticated private DM. The harness must exclude transit observations from endpoint delivery. No persistent mailbox, end-to-end receipt service, or new firmware feature is implemented here.

Plan: one message body, immutable identity, per-recipient state keyed to full identities. Store before replying. Poll a known peer for missing messages, piggyback the previous receipt, retry idempotently with bounded pacing, persist deduplication across resets. Distinguish a missing receipt from a confirmed failure. Compare direct routes, discovery and group send plus directed repair, including all request and reply airtime. Test offline clients, queue saturation, loss of acknowledgments and partitions.
