# Testing and debugging

Use the [verification commands](../../.agents/rules/testing-debugging.md)
for the kind of change you made. Start with the smallest reproducer, then
compare with the parent using the same board profile, settings and input.
For a screen family that runs on the host, a unit may instead compare
against its [reference recordings](../decisions/04-recordings.md) once they exist.
[Rows proven on the Mac](../../.agents/rules/testing-debugging.md#rows-proven-on-the-mac)
says which rows count.
Recordings cover output only. Size, memory and speed
[still need the parent](../../.agents/rules/testing-debugging.md#firmware-checks).
Record what you could check and what still needs hardware.

For byte comparisons across branches, run this in each clean checkout
with the same toolchains, framework packages and local settings.

```sh
CRUST_CHECK_BUILD=1 pio run --disable-auto-clean -e default -j 3
shasum -a 256 .pio/build/default/firmware.bin .pio/build/default/firmware.elf
```

Only `default` uses this option. It replaces the Git suffix with
`-dev-check`, fixes build timestamps and the cached app descriptor's
project name, and removes checkout paths from compiler output. Record
the revision alongside the hashes. Leave the variable unset for normal
development builds. Release profiles always use their configured versions.

The C3 profiles share exact IDF component constraints in
`[firmware_tuned_c3]` in [platformio.ini](../../platformio.ini).
Changing a constraint rebuilds the cached Arduino core. Pioarduino
removes the generated `dependencies.lock` after that rebuild.

For a crash, keep the matching ELF and a redacted trace. Follow the
[crash checklist](../../.agents/rules/testing-debugging.md#debugging-crashes)
and [offline decoder guide](rust.md#offline-crash-decoding).
For a panel issue, identify the controller. A correct screenshot can
coexist with an incorrect transfer or visible ghosting.

## Serial hardware checks

Use the opt-in `device_control` environment for X3 and X4 hardware tests.
See [device control](../device-control.md) for logical buttons, expectations,
public fixtures and sleep precautions. The [debugging monitor](../debugging-monitor.md)
shares one USB connection with local scripts and can release it for flashing.
