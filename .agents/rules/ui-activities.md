## UI and Orientation Guidelines

### Orientation-Aware Logic

Use `renderer.getScreenWidth()`, `getScreenHeight()`, and
`getOrientedViewableTRBL()`; never assume panel dimensions or bezel margins.
Shared UI hosts own controls; `GUI` supplies theme metrics/chrome and
`GfxRenderer` supplies drawing and oriented geometry.
Derive fonts, colors, and layout from those contracts rather than hardcoding them.

### Shared UI and input

Use the Rust UI list hosts for lists and tabbed lists, `UiAppHost` for custom
FreeInkUI layouts, and existing popup/dialog hosts.
Keep interaction-table publication and the `uiReady` handshake in `UiAppHost`.
Consult the relevant section of [touch/UI guidance](../../docs/contributing/touch-and-ui.md)
when changing a screen.

- `ButtonNavigator` owns navigation press/hold callbacks (`onPress`,
  `onContinuous`, `onPressAndContinuous`). The release-based helpers were
  deleted with the C++ list hosts.
- Keep bounded row storage with the activity and reuse it; avoid new per-row allocations
  during repaint. Budget temporary [band plans](display.md) separately.
- Global Home/Back/control-center gestures and header Back taps have shared
  routing. Reader overlays/end-of-book menus consume input before page turns.
  Reuse these owners instead of per-screen gesture or coordinate handlers.
- Cover-grid themes and vector fonts require PSRAM capability; other boards
  retain supported list themes and `.cpfont` fonts.

### Logical Button Mapping

Activities use `MappedInputManager::Button`, not raw `HalGPIO::BTN_*` indices
except in `rust/crates/xp-ffi/src/app/settings/section/buttons.rs`. Front buttons are user-remappable; page buttons
follow `SETTINGS.sideButtonLayout`. Inspect
[MappedInputManager](../../src/MappedInputManager.cpp) for the mapping.

### Input frames and ownership

[ActivityManager::loop()](../../src/activities/ActivityManager.cpp) forwards to the
Rust app driver, which orders `pollRaw`, Rust edge policy, `pollFeedback`, Rust
Home policy and `pollFinish` before activity dispatch. Native transfer loops
still use `MappedInputManager::update()`. Activities read that shared snapshot;
a second update can erase an edge. See `src/MappedInputManager.cpp:24`,
`rust/crates/xp-ffi/src/app/driver.rs:44` and the `runtime_input_shipping` test.

| Query | Physical-button meaning |
| --- | --- |
| `wasPressed()` | Press edge this frame |
| `wasReleased()` | Release edge this frame |
| `isPressed()` | Current held state |
| `wasLongPressed()` | One threshold event, with following-release suppression |

Touch, Home, and shared-button actions may synthesize both edges in one frame.
Trace them before assuming a physical hold. Keep one gesture with one semantic
owner, preserve navigation-repeat cadence, and prevent a long action also firing
the short release action. `wasLongPressed()` already suppresses that release;
The Rust app consumes it before activity dispatch through the mapped-input leaf.

### Activity and popup transitions

Trace the update, originating owner, child/popup, callback, and resumed parent,
including press, release, held-state, and long-press consumers. Prefer completing
the gesture in its original owner when callers permit it. Add a local release
guard only for a demonstrated gap in shared handling.

Initialize a needed guard from the logical button's `isPressed()` state: a
callback may run after the originating edge's frame. Clear it on release and
consume that release frame. Keep independent touch usable.

### Input verification matrix

Run applicable host checks and record scheduled device steps with
button remapping and relevant orientations. Verify these changed paths:

| Scenario | Expected result |
| --- | --- |
| Press opens child/popup | Inherited hold/release causes no unintended action |
| Release opens child/popup | New owner waits for a new gesture |
| Child closes on press | Parent ignores that gesture's release |
| Long press | One long action; no short release action |
| Held navigation | Intended repeats; no extra release action |
| Remapping/orientation | Gesture reaches the intended logical action |
| Touch | Physical-button guards leave independent touch usable |

### Activity Lifecycle and Memory Management

See `src/activities/ActivityManager.cpp:48` and the [Rust application](../../docs/contributing/rust-ui.md#application-ownership).
The Rust application owns the current activity, retained parents and pending
transition. `ActivityManager` forwards native navigation; an accepted legacy
pointer transfers to the Rust owner exactly once. Replace/pop calls `onExit()`
before destruction; push retains the parent, which must remain in the peak
memory budget. Use manager navigation methods from native activities. Home
uses its direct Rust owner and has no native activity class.

Destruction is serialized with rendering through `RenderLock`; `onEnter()`
runs after releasing it. Never call `requestUpdateAndWait()` while holding it.
Free resources in reverse order: stop/delete workers before destruction, release
`onEnter()` allocations in `onExit()`, and close member `HalFile` handles there.
Local file lifetime follows the [HAL contract](architecture-hal.md#file-handle-lifetime).

### FreeRTOS Task Guidelines

`ActivityManager::begin()` owns the shared render task; do not add per-screen
render tasks. Worker stacks are sized in bytes, using call chains and measured
`uxTaskGetStackHighWaterMark()`. Check the existing render stack and
`SET_LOOP_TASK_STACK_SIZE` rather than copying example sizes.
Workers require shared-state synchronization and `vTaskDelete()` in `onExit()`
before activity destruction.

Network flows release WiFi and power locks when they end. Trace the existing
`HalPowerManager` low-power protocol before changing network, sleep, or logging.
For non-PSRAM dictionary memory and `.dict.dz`, consult [dictionary.md](../../docs/dictionary.md).

### Global Font Loading

Built-in definitions start at `src/main.cpp:101`; inspect
`lib/EpdFont/builtinFonts/all.h` and `src/fontIds.h` for the current set.
Built-in glyph data uses static flash storage; rendering caches consume DRAM.
SD/vector fonts have separate runtime ownership. Check `OMIT_FONTS` when changing
registration or build footprint.

### Runtime fonts and cache ownership

[SD-font documentation](../../docs/sd-card-fonts.md) defines discovery, precedence,
styles, sizes, and fallback. `.cpfont` works on all devices; vector TTF/OTF/TTC
requires `CROSSPOINT_VECTOR_FONTS` and enabled PSRAM. Inspect `FontInstaller` and
the web handler for current upload support.

See `lib/GfxRenderer/FontCacheManager.h:33` and `lib/GfxRenderer/FontCacheManager.h:41`.
Use `FontCacheManager::PrewarmScope` for scan/prewarm/render. Mixed built-in,
SD, and vector fonts/styles must remain distinct; SD UI fallback matches UI size.
Distinguish frame cleanup from resident cache release
(`rust/crates/xp-ffi/src/font_runtime.rs:680`).
Use `releaseSdFontCaches()` at established heap-critical transitions to release
rebuildable caches while keeping fonts loaded. Check kerning/ligature view
lifetimes before changing release or reuse.

## Fonts and glyphs

Selected SD UI font data may remain loaded under the 51,200-byte free-heap guard. Release
shaping scratch at chapter or update end and keep vector fonts off C3.
See `rust/crates/xp-ffi/src/font_catalog.rs:465`, `src/SdCardFontSystem.cpp:59`.

Use the built-in UI font only for a missing or unavailable glyph, without retrying the
paint or changing the selected or saved family. Only a vector glyph load failure may
switch the active family for the session.
See `rust/crates/xp-ffi/src/font_catalog.rs:1004`,
`rust/crates/xp-ffi/src/app/scene/list/record.rs:252`, `src/SdCardFontSystem.cpp:47`.

For Files read bounded metrics under preparation lock, admit visible bitmaps after
clipping and avoid card reads during replay. On a metric failure use the same layout path
with built-in glyphs, keep the setting and log once.
See `rust/crates/xp-ffi/src/ui_plan/files.rs:22`,
`rust/crates/xp-ffi/src/ui_plan/files.rs:70`,
`rust/crates/xp-ffi/src/app/scene/list/record.rs:253`.

Admit missed image-hint and confirmed dictionary overlay glyphs in the chosen SD font.
Limit corrected pixels to the overlay strip, keep built-in output, refreshes, commands and
warm reads unchanged and record cold reads and before-and-after strips.
See `src/activities/util/ViewerImagePresentation.cpp:284`,
`rust/crates/xp-ffi/src/app/epub/children/lookup_bands.rs:64`,
`rust/crates/xp-ffi/src/app/epub/children/lookup_bands.rs:87`.

The Settings value popup may share the list glyph cache within its existing cap until
normal eviction. Keep no plan for reuse. Compare warm reads and panel traffic, peak heap
and settled heap after closing, going Home and opening a book.
See `rust/crates/xp-ffi/src/app/scene/list/record.rs:244`,
`rust/crates/xp-ffi/src/font_runtime.rs:443`.
