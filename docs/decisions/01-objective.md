# 1. The port is complete and the application will run on the Mac

2026-12-28

The port phase is closed. Do not port more rows. The goal is the same
firmware for the user, built as a normal Rust program. The application
will be a Rust library on one platform layer. Only that layer will use
unsafe code and C names. It will have device and host implementations
so the same application can run on the Mac.

**Replaces** the goal of moving screens to Rust row by row.

**Unchanged.** [Compatibility and the stop-and-ask list](../../AGENTS.md#rules-that-always-apply)
still apply. Keep the port gate and idiom ratchet as guards.

**Enforcement.** Check the objective by reading. Run the
[port gate](../../scripts/check_rust_ports.py) and
[idiom ratchet](../../scripts/idiom_ratchet.py).
