# Lane kit

These are the extra runners for [lane cases](../README.md#lane-cases). The case
list lives in [lane_set.json](../lane_set.json). Use one revision of this kit
for both sides of a comparison. The step 39 scripts run with the harness
from `5cd7c1d08` on both sides. That harness starts its step lists with `ready`.
The kit copies the current OPDS server, steps and FAT reader over that
harness so all transfer guards use the same fixture.

## Build a test image

Run from the root of a clean, dedicated validation worktree. Check out its
pinned SDK and put Python 3.11 or newer, PlatformIO, Rust and the RISC-V
tools on PATH. To test
an older revision, set KIT to the absolute path of this directory in the
checkout that has the runner. Only older revisions without the tracked
`ui_oracle` profile need a local profile definition to build the images.
Keep the output outside both worktrees.
Use a sibling worktree in the workspaces folder. The tool refuses a symlinked
working directory such as macOS `/tmp` because ccache can retain that spelling
while the compiler maps the physical path. Use `cd -P` to enter the real path.

```sh
KIT="$PWD/test/ui_screens/lane_kit"
IMAGES=/tmp/crust/validation-images
"$KIT/variants" build --kind sleep --out "$IMAGES" --put
"$KIT/variants" check "$IMAGES" --kind sleep --parent "$PARENT_SLEEP"
```

Repeat with `loop` and its own parent. PARENT_SLEEP is the directory containing
`entry.json` printed by the parent build with `--put`. For the first parent,
build each variant once without a comparison. Use a fresh output directory
per commit. Both kinds can share it. A second build of the same kind is refused.

- The tool looks up the plain `ui_oracle` check image for HEAD in
  `/tmp/crust/store` (override with `--store DIR`). Supply `--plain-sha256 HEX`
  to use an independently verified BIN hash instead. Missing local artifacts
  trigger a plain check build. An existing BIN mismatch stops the command.
  Use `--expected-sha256 HEX` to reproduce a specific patched BIN.
- The tool holds `heavy.lock1` for each build, waits for swap on macOS,
  sets `CRUST_CHECK_BUILD=1` and runs PlatformIO with six jobs through
  `scripts/cost.py`. It saves build logs, per-run cache statistics and
  `cost.jsonl` in IMAGES. Do not acquire the lock around the tool.
- The tool restores patched sources and plain artifacts. It leaves the
  incremental build tree warm. Do not edit or build in that checkout during
  a run. Inspect the patch status and hashes in `MANIFEST.json`. Check the
  saved files with `(cd "$IMAGES" && shasum -a 256 -c SHA256SUMS)`.
- `--put` stores a separate gate image keyed by variant kind, patch SHA-256
  and kit script digests in addition to the ordinary check image key.
  `check` verifies the parent entry, the candidate files and the patch scripts
  in both manifests against this kit. The Git diff hash can change when the
  firmware changes. A different kind or script hash requires a matching parent.

## Capture and compare

```sh
python3 "$KIT/lanes.py" run --repo . --ui .pio/build/ui_oracle --sleep "$IMAGES/sleep" --loop "$IMAGES/loop" --out AFTER
python3 "$KIT/lanes.py" compare BEFORE AFTER
```

- `--ui` is the plain `ui_oracle` image of the same commit, for example from the gate store.
- Run each side once into its own fresh folder, then compare. `compare` prints heap differences and
  does not judge them. It also ignores `frames`, the in-between pictures that the emulator samples in host time.
- Name single cases after the options to run only those, in the form that the selector prints.
- `--records DIR` also stores coverage for `core_set.py derive-lanes` and `unreached`.
- The runner takes four emulator slots, all or none, and holds them until the end.
- Clock, plugin, sign-in and web cases use fixed host ports, so they run one after another. Do not run
  two kits on one machine at the same time.
- Each OPDS case has its own server port, the same in every run. The port is on the card, so two ports give two
  `opds.json` files.
- Launch preview starts at 09:00 and advances the RTC with host monotonic time.
  A run of 59 seconds or longer fails before its pictures are accepted.
- Plugin login waits for the completed catalog paints before capturing the
  feed, then waits for the Details paint. The original shot names stay in place.
- Sleep interval samples entry heap after the floating interval dialog paints.
- `rename/*` runs the Files screens in one theme with heap marks and the wire log (`rename.py`, step 40).
- From step 40 the reader draws its page band in Rust. `B/E/instrument.py` puts the `phase` probe there as well;
  for older commits it still uses only the C++ probes.
- From step 45 lists and popups are drawn in Rust. `B/E/instrument.py` puts the `phase` marks there too. The marks say
  what is drawn (`L band`, `E band`, `popup band`, `popup visitor`), not which file draws it. Mark only the function that
  paints, not one that hands the band on. Build the sleep images of both sides with the same kit: an image built before
  25 December 2026 has other marks. The script stops when it finds no Rust list painter, so a rename shows at the build.
