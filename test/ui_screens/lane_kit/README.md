# Lane kit

Captures the supplement cases that `capture.py`, `guard_pair.py` and `opds_download.py` of the
repository cannot run. The scripts are those of the step 39 integration. `lanes.py` and
`build-images` drive them. The list of cases is `test/ui_screens/lane_set.json`.

```sh
export PATH=...           # PlatformIO environment, Rust, RISC-V toolchain
export PLATFORMIO_PACKAGES_DIR=/tmp/crust/base/pio-pinned
mkdir /tmp/crust/heavy.lock1 && ./build-images REPO COMMIT IMAGES; rmdir /tmp/crust/heavy.lock1
python3 lanes.py run --repo REPO --ui UI_ORACLE --sleep IMAGES/sleep --loop IMAGES/loop --out AFTER
python3 lanes.py compare BEFORE AFTER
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
- `rename/*` runs the Files screens in one theme with heap marks and the wire log (`rename.py`, step 40).
- From step 40 the reader draws its page band in Rust. `B/E/instrument.py` puts the `phase` probe there as well;
  for older commits it still uses only the C++ probes.
- From step 45 lists and popups are drawn in Rust. `B/E/instrument.py` puts the `phase` marks there too. The marks say
  what is drawn (`L band`, `E band`, `popup band`, `popup visitor`), not which file draws it. Mark only the function that
  paints, not one that hands the band on. Build the sleep images of both sides with the same kit: an image built before
  25 December 2026 has other marks. The script stops when it finds no Rust list painter, so a rename shows at the build.
- `build-images` copies `platformio.local.ini` from REPO when it exists.
- Both sides use the harness of commit 5cd7c1d08 (`--harness`): its step lists always start with
  `ready`, as these scripts expect. If the firmware changes a screen on purpose, pass a newer harness
  after you adapted the scripts.
