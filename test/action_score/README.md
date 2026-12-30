# X3 action scoreboard

The default host lane runs the scoreboard tests as `action_score`.

Use a fresh APFS directory on an Apple Silicon Mac. The observer needs the
pinned eink-qemu 0.12.0 CLI, QEMU with local clock symbols and plugin headers,
cc, nm, pkg-config, GLib headers and riscv32-esp-elf-nm. Use the host Python
with Pillow and pyelftools. No device or network is needed.

Copy [release.json](release.json) for another release. Give each side a
short name, folder under the image root, firmware.bin size and SHA-256, and
firmware.elf SHA-256 or null. Pin the SHA-256 of the emulator identity file.
The ROM address in [record.py](record.py) and clock calls in
[observer.c](observer.c) are specific to this emulator. Check them again
before changing QEMU. Keep paths free of commas.

From the repository root, run under the machine's QEMU sandbox. The example
uses /tmp/crust/keep and /tmp/crust/emu/emulator-identity.json. Override
these with --images and --identity during preparation.

```sh
A=test/action_score
R=/tmp/crust/score71/runs
python3 -B "$A/record.py" "$R" cp develop crust --prepare --pins "$A/release.json"
python3 -B "$A/record.py" "$R" cp develop crust --jobs 4
python3 -B "$A/compare.py" "$R" cp develop crust > "$R/score.json"
python3 -B "$A/compare.py" "$R" cp crust > "$R/published.json"
```

Preparation composes flash from each bare BIN and freezes the public card
fixtures, settings and scripts from [windows.json](windows.json) in
R/pins.json. This replaces the historical image and card hashes. Keep this
file with the recordings. The scorer also accepts --pins PATH. Without side
names it reads the original SCORE54 layout.

Each process holds one emulator slot and uses a private card clone. Allow
about 600 CPU seconds for 87 runs and 15 GiB of logical card space. Two
passes cover seven scenarios. Five extra passes stop after Files in the EPUB
script and repeat Library and Keyboard. For just the first two passes use
--repeats 1 2 on record.py and --repeats 2 on compare.py. Use --cases and
--repeats to capture missing runs only. Existing run directories are refused.

Read actions first. A rejected row gives its reason in unknown. All requested
sides must agree on both pictures across all repeats. Score a subset separately
to check a pair. Report Sleep only when every side matches. A time wins only
when the ranges are separated by more than both 30 ms and 1% of the slower
mean. Cases retain individual samples, including failed comparisons.
Min Free starts at boot. Never rank by instruction counts. The filter removes
whole functions, including useful work. A missing band helper has zero charge.
