# Release 0.1.12

Owner authorized merging the performance work, publishing the verified benchmark update and releasing on 4 December 2026. No paid spending authorized. Existing public repository CI handles all platform builds/signing; task-owned Raft ashburn:rf-e49f7af4cd5f47be (1 CPU/3GiB, one-hour lease) handles website verification. Original benchmark goal is complete; its exact candidate identities remain in scoreboard.md.

Integrated main eb4c76db (right-click cancellation) by conflict-free jj rebase. PR30 debug logging remains separate. Imported the prior benchmark additions from the preserved enquadre-unix-benchmarks workspace. Public numbers explicitly identify the measured performance candidate, not the newly signed 0.1.12 assets. Release artifact checks and publication are pending.

Website verification passed on Raft: typecheck, production build, and 20 required exports / 580 internal links. Simplification review completed; fixed a garbled multiplication sign and corrected two numeric highlight predicates during final inspection. Repeated methodology copy stays inline because two short prose paragraphs do not need a shared abstraction.
Final website check rfcmd-56c89212de8b458e9c92cc13dd2cb8da passed (exit 0). Raft workspace destroyed and absence confirmed. The release commit includes final accepted receipts and reusable benchmark scripts; intermediate diagnostics remain local.
