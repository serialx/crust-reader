# Drawing and replay

A band is a strip of rows. A receipt describes a completed picture for
replay. A generation identifies a known pair of panel memory planes.
On C3 draw in bands without a framebuffer. Change the commands, bytes,
order, chip-select framing, refresh kinds or counts only by decision.
If the original drawing was wrong, send the correct picture, preserve
refresh behaviour and [list the difference](../../docs/crust-differences.md#pictures-that-differ-on-purpose).
Redraw the clean selection without keeping paint history. Never recreate
an old rendering flaw for byte equality.

Keep no allocation between updates solely to reproduce the last screen
except the bounded cases below. Never release a block and restore it
later to keep the picture reproducible. Reuse ordinary application state without
extending its lifetime. The [verification rules](testing-debugging.md)
distinguish visual checks from transfer comparisons.
A change of how a screen is drawn or recorded also needs the
[displayed source checks](testing-debugging.md#displayed-source).

## Boards and display memory

Use bands throughout the display lifecycle on the C3 X3 with UC8253 or UC8279d and the C3
X4 with SSD1677, UC8179 or UC8279. Leave boards with a PSRAM framebuffer on their buffered
path.
See `lib/hal/HalDisplay.h:17`,
`freeink-sdk/libs/hardware/BoardConfig/include/BoardConfig.h:2389`,
`freeink-sdk/libs/hardware/BoardConfig/include/BoardConfig.h:316`.

Allocate retained history planes only in PSRAM and use the upstream fallback if that
allocation fails. On C3 replay the old picture in bands and retain no history planes in
internal RAM.
See `freeink-sdk/libs/display/FreeInkDisplay/src/driver/RustPanelDriver.cpp:120`,
`rust/crates/xp-ffi/src/display/ssd1677.rs:113`,
`rust/crates/xp-ffi/src/display/ssd2677.rs:111`.

Before moving a controller to bands, compare the recorded transfers against the buffered
path, then check the physical panel separately.
See `test/simple_screen_wire/verify.py:151`.

## Panel transfers and refresh order

If the X3 SPI busy bits remain set for 1,000,000 microseconds, abort without further panel
commands, recovery paint or position commit.
See `freeink-sdk/libs/display/FreeInkDisplay/src/bus/X3BandTransfer.cpp:95`.

Finish font and cache preparation before pinning the resources used for transfer and
validate before the first pixel. Refuse an invalid plan before transfer and treat broken
invariants after transmission starts as fatal on the X3 reader path.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:388`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:416`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:723`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:735`.

On reader updates, validate before polling visible sensors. Sample at most once where the
original update does, never on an abandoned preparation. Match clock, throttle and device
inputs. Count idle prewarming separately. List headers can sample during preparation.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:518`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:527`,
`rust/crates/xp-ffi/src/app/epub/view_values.rs:402`,
`src/components/ListLeaves.cpp:51`.

Freeze all non-sensor status inputs and prewarm glyphs for every possible sensor value
before pinning. Sample only the clock, gauge and charging state at commit, with no later
refusal or extra redraw for a changed peer name.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:351`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:393`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:518`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:527`.

Rebuild the outgoing screen under the first Loading or Indexing popup, including
subfolders. Use white for an unavailable or incomplete canvas, for chapter Indexing after
the successful book index clears the canvas, and for popups before the first replacement
after Quick Resume.
See `rust/crates/xp-ffi/src/app/scene/kept.rs:167`,
`rust/crates/xp-ffi/src/app/files/presentation.rs:805`,
`rust/crates/xp-ffi/src/app/scene/shown/saved.rs:21`.

For X4 SSD1677 use whole-plane gray framing when an overlap-eligible text page and replay
fit and strip framing for image pages. Do not allocate a dummy lease to reproduce a former
shortage.
See `rust/crates/xp-display/src/ssd1677.rs:1191`,
`rust/crates/xp-ffi/src/app/epub/render_resources/renderer.rs:308`.

For X3 portrait Home, list, picker, keyboard, menu, toolbar and popup moves send at most
80 changed byte columns to the new plane before refresh and to the old plane after BUSY,
preserving waveform, refresh kind and count. Use full planes on first paint, after sleep,
wake, power loss, strips, another screen, a wider change or any uncertain baseline.
See `rust/crates/xp-ffi/src/app/scene/list/layered.rs:380`,
`rust/crates/xp-ffi/src/app/scene/list/layers.rs:492`,
`rust/crates/xp-display/src/lib.rs:86`, `rust/crates/xp-display/src/tests.rs:413`,
`rust/crates/xp-display/src/ultrachip/x3.rs:195`.

For split X3 updates publish the pending generation only after a successful matching
finish and old-plane upload. Invalidate on interruption, skipped or failed finish or
intervening operations.
See `rust/crates/xp-display/src/uc8253.rs:774`, `rust/crates/xp-display/src/tests.rs:566`,
`rust/crates/xp-display/src/tests.rs:585`.

A full two-plane monochrome cleanup may preserve the generation only for the same nonzero
source token after successful finish. Invalidate on real gray output, token mismatch,
replacement or failure.
See `rust/crates/xp-display/src/uc8253.rs:870`, `rust/crates/xp-display/src/tests.rs:484`,
`rust/crates/xp-display/src/tests.rs:566`.

Keep split starts and finishes on UC8253, deferred old-plane writes and differential Half
after cleanup. After gray require a full monochrome update before windows and never start
another refresh while BUSY, including late assertions or a hidden second scan.
See `rust/crates/xp-display/src/uc8253.rs:393`, `rust/crates/xp-display/src/tests.rs:484`,
`rust/crates/xp-display/src/tests.rs:544`.

Keep normal performance and output on reachable workloads. Only demonstrably synthetic
failures may simplify output to a partial drawing, omission or existing error. Even then,
keep leases valid and prevent crashes and hangs.
See `test/simple_screen_wire/verify.py:151`,
`rust/crates/xp-ffi/src/app/scene/list/layers.rs:331`.

For caller-selected C3 X4 UC8279 windows compare the aligned bounds and outside pixels
with a 32-bit checksum in the existing four-byte popup slot, leaving the whole-scene
digest unchanged. Use full FAST on a popup, mismatch, absent receipt or different activity
and leave the X3 detector unchanged.
See `lib/hal/HalDisplay.h:12`, `rust/crates/xp-ffi/src/app/scene/list/progress.rs:14`,
`rust/crates/xp-ffi/src/app/scene/list/layers.rs:780`,
`rust/crates/xp-ffi/src/app/scene/list/progress.rs:84`,
`rust/crates/xp-ffi/src/app/updates/replay.rs:110`,
`test/replay_ownership/p33/progress.rs:116`.

Preserve split start and finish on the asynchronous toolbar and picker path. Defer the
old-plane write to normal completion. A pending toolbar update can hold the prepared
drawing and frozen page through idle until the display releases the pending baseline.
See `rust/crates/xp-ffi/src/app/epub/toolbar_bands/pending.rs:72`,
`rust/crates/xp-ffi/src/app/epub/toolbar_bands/pending.rs:257`,
`rust/crates/xp-ffi/src/app/epub/toolbar_bands/pending.rs:423`,
`src/activities/reader/RustEpubResources.cpp:519`.

Keep column history for a visit as a generation and an optional array of 99 column
signatures. Reset it when the screen changes.
See `rust/crates/xp-ffi/src/app/column_damage.rs:6`,
`rust/crates/xp-ffi/src/app/column_damage.rs:68`.

On X3 UC8279d preserve the controller’s DU or GC waveform selection and old-plane
validity. Send CDI before the finishing old-plane write and close the window with
partial-out.
See `rust/crates/xp-display/src/ultrachip/x3.rs:263`,
`rust/crates/xp-display/src/ultrachip/x3.rs:305`.

Treat forced test caps, injected allocation failures and input changes within one transfer
as synthetic only when they cannot occur in ordinary use. Keep normal handling for real
large lists, ordinary images and reachable low memory.
See `rust/crates/xp-ffi/src/app/epub/render_resources/renderer.rs:290`.

## Recorded drawing operations

Count worst-case status shapes and placements inside the composite plan limit of 24,576
bytes. Prepare possible digits and symbols before transfer. Keep final drawing free of
allocation and card reads.
See `rust/crates/xp-ffi/src/ui_plan.rs:31`, `rust/crates/xp-ffi/src/app/scene/list/layers.rs:525`,
`src/components/ListLeaves.cpp:51`.

Record keyboard icons as images within the 24,576-byte plan cap. Only former overflows and
the first fitting frame after them may switch to changed-area uploads, preserving pixels
and refresh kinds, order and count.
See `rust/crates/xp-ffi/src/ui_plan.rs:31`, `rust/crates/xp-ffi/src/ui_plan.rs:1139`.

## Retained data

Borrow existing command arrays under the render lock without increasing capacity,
allocations or lifetime and reject stale contents before transfer. At sleep entry a copy
may hold only used 32-byte commands and labels for that operation and must be freed before
deep sleep.
See `rust/crates/xp-ffi/src/app/scene/list/sleep_copy.rs:349`, `rust/crates/xp-ui/src/scene.rs:107`,
`rust/crates/xp-ffi/src/app/scene/shown_list.rs:479`.

A static Loading popup for a dictionary or word selector may retain a small descriptor of
its text and placement until replacement or exit. Keep pixels out of the descriptor and
leave option dialogs unchanged.
See `rust/crates/xp-ffi/src/app/scene/list/layers.rs:40`, `rust/crates/xp-ffi/src/app/scene/list/layers.rs:89`.

Overlays, screenshots and sleep borrow loaded immutable page and image resources with
independent paint state. Release at last use, before a committed replacement cover and
before deep sleep. Only a pending split update may extend the drawing lifetime through
idle.
See `rust/crates/xp-ffi/src/app/epub/render/pages.rs:146`,
`rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs:88`,
`rust/crates/xp-ui/src/boot/sleep.rs:261`.

Until page replacement or reader exit, keep one 32-bit fingerprint per displayed
illustration, inline for a single image and in one array of four bytes per image for
multiple images. Publish only after a completed paint.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:333`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:537`,
`rust/crates/xp-ffi/src/app/epub/render/pages.rs:37`,
`rust/crates/xp-ffi/src/page_render/images/resident/history.rs:21`.

On every C3 band path the open reader may keep a 60-byte registry including a 32-byte
committed peer label. Clear the label on page replacement. Release the registry on exit.
Do not retain idle pixels in it.
See `rust/crates/xp-ffi/src/app/epub/render/pages.rs:36`,
`rust/crates/xp-ffi/src/app/epub/render/pages.rs:52`,
`rust/crates/xp-ffi/src/app/epub/render.rs:114`,
`rust/crates/xp-ffi/src/app/epub/render.rs:681`.

During one Loading sequence cache only visible file names, flags and navigation inputs,
falling back to a scan if allocation fails. Keep within the 4,096-byte target and release
on the first complete destination screen or failure.
See `rust/crates/xp-ffi/src/app/files/presentation.rs:713`,
`rust/crates/xp-ffi/src/app/files/presentation.rs:805`.

Across all C3 detections Home may cache one-bit cover masks and dimensions for a visit
with at most 24,576 bytes of pixels in total. Release on exit, before sleep, on reload or
theme or orientation change, and use a placeholder under memory pressure.
See `rust/crates/xp-ffi/src/app/home/masks.rs:4`,
`rust/crates/xp-ffi/src/app/home/masks.rs:31`,
`rust/crates/xp-ffi/src/app/home/masks.rs:64`, `rust/crates/xp-ffi/src/app/home.rs:238`.

With vocabulary history enabled, lazily load optional series metadata on lookup. Bound the
name to 160 bytes, omit missing metadata on allocation failure and release the cache on
disable or book close.
See `rust/crates/xp-ffi/src/app/epub/vocabulary.rs:8`,
`rust/crates/xp-ffi/src/app/epub/vocabulary.rs:80`,
`rust/crates/xp-ffi/src/app/epub/guarded.rs:132`.

File Transfer may hold compact QR modules and frozen labels for sleep, preparing pixels
after teardown and releasing everything before deep sleep. Preserve the visible underlay
when a sleep subscriber runs.
See `rust/crates/xp-ffi/src/app/transfer/paint/bands.rs:82`, `rust/crates/xp-ffi/src/app/scene/list/sleep_copy.rs:349`.

## Reading and recovery

Reserve chapter inflate scratch before Indexing and, for EPUB chapter or XTC page
allocation failures, keep the previous complete page and position on real preparation
shortage. Retry on the next input and keep the normal error screen for damaged files.
See `rust/crates/xp-ffi/src/app/epub/book_render.rs:84`,
`rust/crates/xp-ffi/src/app/epub/book_render.rs:378`,
`rust/crates/xp-ui/src/xtc.rs:27`,
`rust/crates/xp-ffi/src/app/epub/section_owner/lifecycle.rs:178`.

Where the chapter owner allows retention on shortage, release font caches and retry the
failed allocation once. Use the saved page and position for recovery. Keep no extra
backup. Other screens follow their own refusal or fallback paths.
See `rust/crates/xp-ffi/src/app/epub/section_owner/lifecycle.rs:178`,
`rust/crates/xp-ffi/src/app/epub/book_render.rs:84`,
`rust/crates/xp-ffi/src/app/epub/section_owner/mod.rs:65`.

On known chapter allocation failure retain the partial section file and committed offset
for redraw, without publishing a completed section. Do not add another recovery layer if a
retry has already replaced that source.
See `rust/crates/xp-ffi/src/app/epub/section_owner/lifecycle.rs:686`.

Build up to eight pages in the foreground on cold open.
See `rust/crates/xp-ffi/src/app/epub/book_render.rs:18`.

## Images and cover art

On a cold page send the FAST placeholder before extracting and decoding into the existing
image cache for the second update. Preserve both updates’ footer samples and counters and
leave no partial cache on failure.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:316`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:329`,
`rust/crates/xp-ui/src/reader/render.rs:383`.

When redraw fits, show the normal picture and feedback even if a removed pixel backup
would have failed. Show newly affordable XTC pages and never simulate a removed backup
allocation.
See `rust/crates/xp-ffi/src/app/home/masks.rs:64`,
`rust/crates/xp-ffi/src/app/epub/xtc/resident.rs:162`.

For replay, validate each illustration against its fingerprint and try source recovery
when unavailable. An overlay can use a placeholder for an unavailable image. Ordinary
replay rejects that loss. Allocation failure can refuse preparation even for an overlay.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:823`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:861`,
`rust/crates/xp-ffi/src/page_render/images/resident.rs:216`,
`rust/crates/xp-ffi/src/page_render/images/resident.rs:388`.

Preserve thumbnail pixels without introducing quarter-scale JPEG thumbnail decoding, keep
extracted EPUB image files and retain the UC8253 delay of 200 ms after half or full
refresh.
See `rust/crates/xp-display/src/uc8253.rs:435`,
`rust/crates/xp-ffi/src/page_render/images.rs:304`,
`rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:329`.

Support ordinary full-page images up to 792 × 528 at two bits per pixel on a normally
loaded X3. On true exhaustion keep text and omit the image or cover using a placeholder,
with no second painter, and log rare plan refusals while drawing what fits.
See `rust/crates/xp-display/src/tests.rs:288`,
`rust/crates/xp-ffi/src/app/epub/render_resources/renderer.rs:201`,
`rust/crates/xp-ffi/src/app/epub/render_resources/renderer.rs:290`.

If a file changes between updates, rebuild from the current source and record the
differing transfers. Keep no saved rectangle and compare ordinary replay with unchanged
inputs.
See `rust/crates/xp-ffi/src/app/epub/render_resources/bands.rs:861`,
`rust/crates/xp-ffi/src/page_render/images/resident/history.rs:21`.

## Screenshots and console

Stream a band-path serial screenshot as framed chunks of one complete logical frame or
report an error. Freeze the source under the render lock, release the lock for
transmission and avoid a full payload allocation.
See `src/util/SerialScreenshot.h:48`, `src/util/SerialScreenshot.h:80`,
`src/main.cpp:644`.

Hold the power lock only during host-requested band capture, leaving sleep and idle policy
unchanged.
See `src/main.cpp:643`, `src/main.cpp:647`.

Keep the reader toolbar’s last committed descriptor until a replacement commits so a
refused replacement still yields the visible screenshot. Fit long titles in the existing
allocation.
See `rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs:53`,
`rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs:297`.

Text Settings and Details forget the old presentation before rebuilding. A refused build
can leave the old picture visible without a capture source. A failed band preparation can
fall back to scene painting. Check capture against the actual published source after
successful replacement. Do not require a particular screenshot for injected failures.
See `rust/crates/xp-ffi/src/app/epub/children/text/view.rs:234`,
`rust/crates/xp-ffi/src/app/catalog/details/page.rs:339`.

Keep the serial console limited to `CMD:SCREENSHOT`.
See `src/main.cpp:636`.
