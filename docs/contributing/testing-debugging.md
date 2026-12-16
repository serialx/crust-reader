# Testing and debugging

Use the [verification commands](../../.agents/rules/testing-debugging.md)
for the kind of change you made. Start with the smallest reproducer, then
compare with the parent using the same board profile, settings and input.
Record what you could check and what still needs hardware.

For a crash, keep the matching ELF and a redacted trace. Follow the
[crash checklist](../../.agents/rules/testing-debugging.md#debugging-crashes)
and [offline decoder guide](rust.md#offline-crash-decoding).
For a panel issue, identify the controller. A correct screenshot can
coexist with an incorrect transfer or visible ghosting.
