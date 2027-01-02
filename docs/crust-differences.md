# How Crust differs from CrossPoint

Compare a Crust release with the CrossPoint version before `-crust` in its tag.
Crust releases are normal GitHub releases, and the updater offers them.
They are still part of an experiment. The updater does not offer pre-releases
(tags that end in `rc`).
The [compatibility goal](../README.md#compatibility-goal) covers
books, reading positions, settings and the SD-card layout.

## Updates

Crust checks the latest stable release of `serialx/crust-reader` on GitHub.
A tag such as `2.1.0-crust.1` gives the matching CrossPoint version followed by
the Crust revision. The revision starts at 1 for each CrossPoint version.
The reader compares the three CrossPoint numbers first, then the revision.
A release candidate can update to the stable release with the same numbers.
The reader ignores other tag formats. It looks for `crust-<tag>-<board>.bin`
so that an update keeps you on Crust and matches your device.

Sync, Plugin Hub and font downloads still use CrossPoint's services.

## Sync in debug builds

When Crust loads older KOReader Sync settings, it can keep the previous
default server. In 2.1.0-crust.9 the debug log says “pinning legacy server” in
place of the server address. The release image omits this message.

## Cancelling Forget Network

When you open “Forget Network?” from the Wi-Fi list and cancel, Crust
returns to the same row without scanning again. CrossPoint 2.1.0 scans
again on cancel. Both scan again when you confirm removal.

## QR codes for longer text

CrossPoint 2.1.0 sometimes puts more text in a QR code than it can hold.
A phone may then fail to read the code. Crust had the same problem.
Since 2.1.0-crust.9, **Show page as QR** and plugin sign-in use the next
larger code that fits the page text or sign-in link. The limit is still
2,953 bytes. Codes that already worked look the same.

## Charging symbol on the X3

On an X3, the battery level can briefly jump to 100% while the reader
is discharging. The charging symbol can also disappear while the battery
is still charging. Both problems are fixed in 2.1.0-crust.9. The symbol
still depends on a positive charging current. It can go away when the
battery is full even if the cable stays connected.

This is an upstream bug. The source of CrossPoint 2.1.0 shows that both
problems can occur on either X3 panel type. We did not reproduce them on
a device running CrossPoint. Commit `67cd59b8e` pins FreeInk SDK `f588436`.
Both panels use the same gauge (`BoardConfig.h:1108,1140`), and neither
has a lock around the two byte reads (`I2cBusLock.h:16,46–54`).

- The drawing task, `ActivityManagerRender`, draws the header and reads
  the percentage and charging state (`src/activities/ActivityManager.cpp:65,92`,
  `src/components/themes/BaseTheme.cpp:339–341`,
  `lib/hal/HalPowerManager.cpp:208–222`).
- At the same time, Arduino's `loopTask` can read the current to check
  for USB power (`cores/esp32/main.cpp:52,82`, CrossPoint `src/main.cpp:1010`,
  `src/MappedInputManager.cpp:19`, `lib/hal/HalGPIO.cpp:179,350–366`).

The SDK reads each gauge register through Arduino's shared Wire buffer
(`libs/hardware/BatteryMonitor/src/BatteryMonitor.cpp:72–78`).
CrossPoint's `platformio.ini:10` selects pioarduino 55.03.311 with
Arduino-ESP32 3.3.11. Its `libraries/Wire/src/Wire.cpp:528–547` releases
the lock before the SDK calls `read()` twice (`Wire.cpp:580–589`).

A second read can replace the buffer between the first reader's two
bytes, so 80% and a current of −80 mA can give `0xff50`, displayed as
100% (`BatteryMonitor.cpp:550–551`). If the second reader empties the
buffer, the missing high byte reads as `0xff`, making a positive current
look negative and hiding the symbol (`Wire.cpp:580–589`,
`BatteryMonitor.cpp:620–622,1008–1012`).

Crust has kept the percentage bytes together on the first panel (UC8253)
since 8 December 2026 (SDK `9be8129`). From 2.1.0-crust.1rc through
2.1.0-crust.8, the charging symbol could still disappear on both panels
and the percentage could jump on the second panel (UC8279). In
2.1.0-crust.9, SDK `40e1c30a4` protects the current on the first panel
and `76781270f` protects both readings on the second. The host test in
`test/hal_policy/gauge` overlaps the two checks on both panels.
Other boards that read their gauges through the same shared buffer are
unchanged.

## Book covers on Home

In dark mode on the X3 and X4, Home keeps its dark background but
shows the covers as they appear in light mode. This works in all four
themes in 2.1.0-crust.9, as in CrossPoint 2.1.0. From 2.1.0-crust.1rc
through 2.1.0-crust.8, the covers could appear with black and white
reversed.

While the covers load, CrossPoint 2.1.0 leaves a thin, empty frame for
each book. Crust shows an open book near the top of each frame and fills
the lower part with a solid shade. You can see this in both light and
dark mode, with a built-in font or a font from the SD card. The
difference disappears when the covers appear.

On a cold start with several missing thumbnails, you may see one fewer
flash on Home. CrossPoint requests a redraw after each cover, so timing
can make the same picture appear twice. Crust requests one redraw when
the whole batch is ready. A button press or a power event during loading
can still cause another refresh.

## Joined letters in the book title

Since 2.1.0-crust.1, Crust can join “f” and “i” into one glyph (ﬁ) in
the reader’s status line when you use a font from the SD card.
CrossPoint 2.1.0 drew two letters in our landscape test. In the word
“fit” in the book title, the joined letters added one dark pixel.
The text on the page looked the same.

Crust prepares the title separately and uses the font’s ligature table
(`rust/crates/xp-ffi/src/app/epub/status_paint/prepared.rs:251–274`,
`rust/crates/xp-core/src/sdfont/pool.rs:1495–1505` and
`rust/crates/xp-core/src/textm/draw.rs:141`). CrossPoint 2.1.0 draws
the title with the small font and checks glyph coverage when a fallback
font is available (`src/components/themes/BaseTheme.cpp:1025–1030`,
`lib/GfxRenderer/GfxRenderer.cpp:860` and
`lib/EpdFont/EpdFontFamily.cpp:45–48`).

## Letter spacing in a button hint

With a menu font from the SD card, two letters in a button hint can
sit farther apart after other screens have loaded letters of the small
font. In our X3 landscape test with NotoSans, we opened a book, saved
one bookmark and opened the reader menu again. Only “ow” in “Down”
at the bottom differed from CrossPoint 2.1.0 (128 pixels in one hint).
On the first visit to the Bookmarks list, both readers showed the wider
spacing. Built-in fonts are unaffected.

CrossPoint 2.1.0 keeps the letters it has already loaded when it adds
more letters to the small font (`lib/EpdFont/SdCardFont.cpp:1306–1385`).
Crust can replace them with just the letters for the current screen
(`rust/crates/xp-ffi/src/font_runtime.rs:428–476`). That can leave
out a spacing adjustment, but saves memory. For the small font on
that menu, we modelled 2,942 bytes for 19 letters in Crust and 3,939
bytes for 38 letters if Crust kept the earlier letters too.

## Cached EPUB pictures

Since 2.1.0-crust.1, Crust saves decoded EPUB pictures in files ending
in `.px2`. CrossPoint 2.1.0 uses `.pxc`. The files in our test held
the same bytes. After you switch firmware, the reader cannot
reuse the other firmware’s copy. It decodes each picture once more
when you reach it. Both files stay on the SD card and take up space.

Crust changed the ending in `29d0100ee` to avoid reusing old PNG output.
See `rust/crates/xp-core/src/assets/image.rs:67–73,603` in Crust and
`lib/Epub/Epub/blocks/ImageBlock.cpp:43–48` in CrossPoint 2.1.0.

## TrueType fonts on the SD card

From 2.1.0-crust.1rc through 2.1.0-crust.8, readers with PSRAM, including
the MetalIO EInk4, could load a whole TTF file of up to 6 MiB for each
style. A large UI font could slow startup and leave little memory free.
In 2.1.0-crust.9, Crust streams these files from the card as CrossPoint
2.1.0 does. It can keep up to 1 MiB of the start of each file in memory
when the largest free PSRAM block leaves more than 256 KiB to spare.
The Xteink X3 and X4 do not load TTF files.

Letter spacing can change for fonts that earlier versions already
streamed because the file exceeded 6 MiB or did not fit in memory.
On boards with PSRAM, Crust now uses the same pair spacing (kerning)
as CrossPoint 2.1.0. For each open face, the memory budget for the
GPOS and GDEF tables together rose from zero to 256 KiB. Crust loads
them only when needed. If they exceed the limit or the allocation
fails, the font still works without that spacing adjustment.

## Opening the Library

From 2.1.0-crust.1rc through 2.1.0-crust.8, opening the Library on a
touchscreen reader could leave Home or the rebuilding message on the
screen. With a normal index, Crust rejected the page because the header
had three buttons. In 2.1.0-crust.9 the list appears with Back, Search
and Refresh. The button-only X3 and X4 were unaffected.

Crust Reader paints the Library list once when you open it. CrossPoint
2.0.0 can paint the same list twice. You may notice an extra blink or a
short delay in CrossPoint. If the index needs rebuilding, Crust still
shows the rebuilding message before the list.

This is an upstream bug. In CrossPoint commit `42d58daaa`,
`LibraryListActivity.cpp:90` requests a refresh through
`UiTabListActivity.cpp:25` and `UiListActivity.cpp:32`.
`LibraryListActivity.cpp:119` requests another. Crust commit `d77451780`
combines the two requests.

## Chunked request bodies

CrossPoint accepts an HTTP request with `Transfer-Encoding: chunked` as an
empty body. A WebDAV `PUT`, for example `echo x | curl -T -`, then answers
`201` and creates an empty file. Crust refuses the request with
`411 Length Required` and creates no file. Chunked request bodies are not
supported; send a `Content-Length` header instead. A request that has both
`Transfer-Encoding` and `Content-Length` is refused the same way.

## Interrupted uploads

If a client sends only part of a WebDAV `PUT` and closes its sending side
early, the reader closes the connection. In the emulator, CrossPoint 2.1.0
took about 10 seconds of guest time to close it. Crust's Rust HTTP parser
took about 32 ms. Both readers answered a later `GET` for the file with
`404 Not Found`.

## Files behind a leftover long name

A power cut, a reset or a card removal during a delete or rename can leave a
part of the old file name on a FAT32 card. When a file with a short name such as
`cover.bmp` later takes the next place in the folder, CrossPoint 2.1.0 stops
listing the folder there. Files, the Library, the web page and WebDAV then miss
every later file, and saving a file under the old long name fails. Deleting the
folder removes the files that are still listed and then fails.

This is a difference from CrossPoint 2.1.0 since 2.1.0-crust.7: Crust lists the
whole folder, deletes it and saves the file. 2.1.0-crust.6 and older have the
same defect as CrossPoint. Crust writes nothing to the card for this, and the
leftover name stays. A file whose own long name is damaged appears under its
short name, for example `THE_LO~1.EPU`. To remove the leftover name, check the
card for errors on a computer.

This is an upstream defect in SdFat 2.3.1. Crust repairs its copy in two places
with one patch for each (0004 and 0005 in
[`scripts/sdfat_patches`](../scripts/sdfat_patches/)):

- listing a folder (`FatFile.cpp:673`);
- finding a file, or saving it, after a leftover name (`FatFileLFN.cpp:345`).

The host tests in
[`test/sdfat_names/SdFatNamesTest.cpp`](../test/sdfat_names/SdFatNamesTest.cpp)
check both. exFAT cards do not have the defect.

**Known gap:** one case stays the same as in CrossPoint 2.1.0. When a file is
saved and its long name comes directly behind a leftover one, for example because
the leftover name is the last entry of the folder, the file is listed but does
not open. Saving it once more makes a second file with the same name
(`FatFileLFN.cpp:335`).

## Back and the power button on the server pages

On the File Transfer page (Join Network and Create Hotspot) and on the Calibre
page, CrossPoint 2.1.0 sometimes ignores a press of Back or of the power button.
It reads the buttons too rarely while it waits for requests. The shorter the
press, the more often this happens. A hold of the power button that is a little
longer than the sleep limit can be ignored, and on the Calibre page a hold a
little below the limit can put the reader to sleep. Crust reads the buttons again
soon after one is pressed. A press of Back of 60 ms or longer always leaves the
page, and the power button works as on every other page. While the reader is busy
with a request, for example a download, it can still miss a press.

This is a difference from CrossPoint 2.1.0 since 2.1.0-crust.8. Lost presses in
the emulator on the X3, both pages together:

| Press | 2.1.0-crust.7 | 2.1.0-crust.8 |
| --- | ---: | ---: |
| Back, 80 ms | 18 of 20 | 0 of 40 |
| Power button, 150 ms and 600 ms | 27 of 80 | 0 of 80 |

The host tests in
[`rust/crates/xp-ui/tests/transfer_back.rs`](../rust/crates/xp-ui/tests/transfer_back.rs)
run the loops of both pages.

If you answer “Save password for next time?” with Back, the page opens and stays
open. By source reading, the release of that press can close it in CrossPoint 2.1.0.

## LCP-protected books

Crust has no release key to enrol a device for LCP. On a fresh device you
may be able to download a protected book, but Crust cannot unlock it.
Use an official CrossPoint release if you rely on LCP.

If you switch from CrossPoint, a book with a usable key already on the card
can still open. Crust can also try an existing device identity. Whether the
service will accept it has not been verified.

Since 2.1.0-crust.9, if Crust runs out of memory at the first check for protection
in an EPUB, it stops and shows "Memory error". Press **OK** and try again
later. This can also happen with an unprotected book. Earlier versions
could treat the book as unprotected and try to open a saved chapter.
The book and its saved chapters stay unchanged.

In builds with a release key, the LCP device enrolment request includes
a public key. If memory ran out while encoding it, the reader could send
`-FAIL-` in its place. Since 2.1.0-crust.9, Crust sets aside enough space for the
encoded key and no longer sends that error text. Crust releases still
have no release key.

## Opening OPDS book details

When you open an OPDS book with no separate publication link or cover to
fetch, Crust Reader in 2.1.0-crust.9 waits for “Loading…” to appear before showing
Details. CrossPoint 2.1.0 can skip that first refresh if Details opens
before the display task runs. On X3 this adds one refresh on openings that
would otherwise skip the message. When a publication or cover needs
fetching, the request can still run while the display draws the message.

## Starting an OPDS download

In 2.1.0-crust.9, Crust finishes drawing the download title before sending the
first request. In the sign-in test, the reader showed the title, then
“Signing in…” and then the progress bar. CrossPoint 2.1.0 and earlier
Crust builds can send the request while drawing. A quick reply can then
leave the title on screen until the progress bar appears.

## Running out of memory in the OPDS browser

When the device runs out of memory while you browse, search or download
from an OPDS catalog, Crust shows "Memory error" and the browser stays
usable. CrossPoint restarts the device at these points, because its
allocations abort. Paths, saved sign-in tokens and downloaded files stay
the same.

This also applies to the sign-in that Crust retries once when a download
gets "401 Unauthorized". If memory runs out during that sign-in, the
download ends with "Memory error", not as if the sign-in was refused. A real
401 still ends as it does in CrossPoint.

Since 2.1.0-crust.9, "Memory error" also appears if Crust runs out of memory
while decoding a saved server password or request header in **OPDS Servers**
or the server picker. The same applies to the saved LCP device identity
when you unlock a book through OPDS. Earlier builds could save an empty
value in place of the original. Crust now keeps the file on the card and
blocks saves to it until it can load it again.

The Rust places that showed the message on 19 December 2026, under
`rust/crates/xp-ffi/src/app/catalog/`:

- `opds.rs` lines 432, 495, 501, 541, 548, 557, 676, 710, 738 and 803;
- `opds/acquire.rs` lines 97, 110, 121, 125, 151, 188, 195, 263, 285
  and 293. Line 151 also covers the download sign-in
  (`opds/requests.rs` lines 206–211);
- `opds/details.rs` lines 85, 95, 113, 127, 134, 144, 155 and 184.

At `opds/acquire.rs` line 368 and `shell.rs` lines 491 and 516,
CrossPoint shows the same message.

## Small files inside an EPUB

Crust used to reserve a full input buffer even for a short file when
reading compressed data in chunks. In 2.1.0-crust.9, it can use a buffer as
small as the compressed file. This can let a book open when
memory is short. If the smaller request also fails, the reader handles
the error as before.

## Very long comments and words in an EPUB

A very long XML comment, attribute value or processing instruction can
stop either reader from opening a chapter. Both show
“Failed to index - invalid book”.

In the X3 emulator, Crust 2.1.0-crust.9 could open a chapter with a comment
about twice as long as CrossPoint 2.1.0 could handle. The longest comment
that worked contained 65,438 bytes of text in Crust and 32,670 bytes in
CrossPoint. One more byte made the chapter fail to open in each reader.
The limits depend on free memory and where the comment starts.

<!-- CMT56, cmt56-proof.tar.gz, run/shots/first.png in rel-comment65438-small,
rel-comment65439-small, pub-comment32670-small and pub-comment32671-small.
See also {ui,cp}-{attr,pi}100000-small and {rel,pub}-original-steps. -->

On the X3 and X4, 2.1.0-crust.10 now shows the **Back** hint on this
error page and on “Bluetooth still busy. Reopen the book”. It was missing
from 2.1.0-crust.1 to 2.1.0-crust.9.

<!-- Crust book_render.rs lines 466, 539, 721–748 and 957, scene/overlay.rs
lines 428–439 and 499–530. In 2.1.0-crust.1 see book_render.rs lines 650–662 and GfxRenderer.cpp
lines 133–140. CrossPoint 2.1.0 EpubReaderActivity.cpp lines 1775–1781, 1853,
1905 and 1988. -->

When we tried to open a chapter with a single word of 100,000 letters in
the X3 emulator, Crust returned to the file list. CrossPoint 2.1.0 restarted.

<!-- CMT56, cmt56-proof.tar.gz, rel-word100000-extended/run/console.jsonl
lines 52–55 and pub-word100000-extended/run/console.jsonl line 97. -->

## Fixes in 2.1.0-crust.10

2.1.0-crust.9 had the following faults. We did not check earlier releases
for them. In each case, 2.1.0-crust.10 now follows CrossPoint 2.1.0.

- **Landscape.** Button labels could disappear when you turned the reader
  sideways. They now stay visible.
- **Home.** With no recent books, the RoundedRaff theme could leave out
  the battery and clock. Home now shows both when enabled.
- **Dialogs and keys.** Confirmation boxes, the options in Plugin Hub
  and updates, and the **Go to %** keys could sit too low or off centre.
  They now fit the available space in each orientation.
- **Status preview.** The letters in “AM” and “PM” could look too small
  with a menu font from the SD card. The preview now uses those letters
  from the selected font when it has them.
- **Saved chapters.** Crust left out the shaping table of an SD-card
  font when checking which font a saved chapter used. It now includes
  that table, so it may lay out an old chapter once more and then reuse
  the new layout.
- **Font downloads.** Crust asked for a refresh after each block of data.
  It now redraws the progress bar at most once every five seconds.
- **Bookmarks and Clippings.** With a menu font from the SD card, the
  first long press on **Confirm** could open nothing on either list.
  It now opens the pop-up.
- **Transparent sleep.** With a menu font from the SD card, going to
  sleep from the reader menu, a reader list or **Text Settings** could
  bring up the default sleep screen. The picture now appears over the
  screen you were reading.
- **Dictionary.** After you returned to the book from a lookup, the
  words stayed selected and the hint still said **Look Up**. The cursor
  now rests on one word and the hint says **Select**.

## CrossPoint repairs after 2.1.0

CrossPoint made these repairs after 2.1.0. The first Crust release
to include them is `2.1.0-crust.11`. In these cases Crust follows the
later CrossPoint behaviour.

- **Automatic page turn.** The reader stays awake while pages turn
  automatically. The sleep timer starts again when turning stops, even
  if the reader gets stuck loading the rest of a chapter (19468929).
- **Wi-Fi scan.** If the radio refuses a scan just after a failed
  connection, Crust tries again up to three times. Scanning can take
  about two seconds longer (e0f8fa18).
- **Wi-Fi connection.** On each visit to Wi-Fi, the first saved network
  gets 15 seconds to connect. Later automatic attempts get seven seconds
  each. Manual connections still get 15 seconds (665c2ec2).
- **End-of-book menu.** While the next-book menu is open, a short press
  of **Power** assigned to **Footnotes** or **Create clipping** leaves
  the menu in control (5532bb74).
- **SD fonts.** The `cjk` preset now includes U+3200 through U+32FF.
  Convert the font again to include characters such as ㈱, ㉑ and ㋐
  if the original font has them (b9de0a5d).
- **Manage Fonts.** A TTF family with the same name as a downloadable
  font appears as installed and is skipped during updates. Crust asks
  before deleting a family folder and leaves loose files alone. After
  a failed deletion, **Retry** reloads the list (36db3175).
- **System folders.** The web file manager, WebDAV and the Library ignore
  letter case when checking `XTCache` and `System Volume Information`.
  The file manager also checks the name without leading spaces or trailing
  spaces and dots. Books in those folders disappear from the Library on
  its next scan (8be00a4d).
- **Browser uploads.** If the browser refuses to open a WebSocket, the
  Files page retries the upload over HTTP and uses HTTP for the rest of
  the batch. You can cancel the retry (c23953ee).
- **Reading position.** When Crust opens an EPUB, text, Markdown or XTC
  book and cannot read the saved position, it keeps the existing file
  until you move and the new position saves successfully (56663886).
- **Time zones.** Vancouver now appears with Phoenix at fixed UTC−7.
  An earlier **Los Angeles / Vancouver** selection still follows Los
  Angeles daylight saving time. Choose **Phoenix / Vancouver** for
  fixed UTC−7 (8e1067ac).
- **Bluetooth.** Pairing another remote no longer erases the first
  remote’s keys. If a remote already lost its keys, pair it again
  (82bb8a3c).

## Rust and C++

The rewrite is gradual. The [Rust crates](../rust/crates/) divide the work as follows.

- `xp-core` parses EPUBs, stylesheets and fonts and handles image data.
- `xp-layout` lays out paragraphs, chapters and pages.
- `xp-ui` describes screens and draws their contents.
- `xp-display` controls how e-ink panels update.
- `xp-ffi` connects Rust to C++ and runs application logic, including the EPUB session.

C++ still handles hardware access through the FreeInk SDK, physical file reads
and writes, the render task and parts of image and font handling.
Since 2.1.0-crust.5 Rust also draws the lists, option popups, keyboard, messages
and update screens. The old C++ code for lists is removed.
Since 2.1.0-crust.8 three more parts are in Rust, and their C++ code is no longer
in the firmware:

- the table of all settings, with loading, saving and the web settings page
  ([`settings/table.rs`](../rust/crates/xp-ui/src/settings/table.rs));
- reading and converting BMP pictures, and the page memory of the picture viewer
  ([`image/bmp.rs`](../rust/crates/xp-core/src/image/bmp.rs),
  [`viewer/page.rs`](../rust/crates/xp-ffi/src/app/viewer/page.rs));
- the shaper for Indic text ([`xp-shape`](../rust/crates/xp-shape/)).

Since 2.1.0-crust.9, Rust also records the button hints in the
[image viewer](../rust/crates/xp-ffi/src/app/viewer/hints.rs) and draws the
[Set Sleep Cover?](../rust/crates/xp-ffi/src/app/viewer/device/diagnostic.rs)
question on the X3 and X4.
The language split requires no book conversion or new settings.

## Drawing without a framebuffer

On the X3 and X4, Crust draws horizontal strips and sends them to the panel.
It can draw the previous picture again when the panel needs it. This leaves
more RAM for books, images and fonts. Drawing twice can slow down screen
changes. The strips do not change the page layout. Boards such as the X4 Pro
keep a full framebuffer in external RAM.

- **Selection changes.** The X3 can send just the changed columns when you
  move through a list or menu. The panel still refreshes the same area.
  The X4 sends full pictures. On the X3 with a UC8253 panel, the toolbar
  can respond sooner because the firmware starts a refresh without waiting for it to finish.
- **Progress bars.** On the X4 with a UC8279 panel, Crust compares a checksum
  of the surrounding picture before refreshing just the progress area.
  A mismatch causes a full refresh. Different pictures could in theory have the same checksum.
- **Calibre on the X4 Pro and X4 Classic with UC8279.** During a transfer,
  CrossPoint 2.1.0 refreshes only the status area
  (`CalibreConnectActivity.cpp:176–179,240–246`, `HalDisplay.cpp:65–75`).
  Crust refreshes the whole screen on these boards
  (`xp-ffi/src/app/transfer/paint.rs:493–526`). A change here awaits a
  check on hardware.
- **Calibre status on the X4 with UC8279.** In 2.1.0-crust.10, Crust
  refreshes just the status area during a transfer if the rest of the
  screen is unchanged. If anything outside that area has changed since
  the last refresh of the same visit, Crust refreshes the whole screen once.
  This can happen when the clock shows a new minute,
  the battery indicator changes or a memory error message covers the page
  while Crust copies a file name (`xp-ffi/src/app/transfer.rs:157–161,455–501`,
  `xp-ffi/src/app/transfer/paint/bands.rs:144–156,181–187`).
  By source reading, CrossPoint 2.1.0 refreshes only the status area during
  the same visit, so the old heading stays until the next full refresh
  (`CalibreConnectActivity.cpp:176–179,195–198,240–245`).
- **Home.** Crust keeps decoded covers in RAM while Home is open so that
  moving the selection can reuse them without reading the card again.
- **SD-card fonts.** Crust collects the characters it needs from the final
  visible text. A missing glyph can appear in the built-in font without
  changing your saved choice.
- **Built-in Noto fonts.** Since 2.1.0-crust.9, Crust can draw one character without
  asking for memory for a whole group of characters. When memory is short,
  a page that failed to draw for that reason can now appear.

## Pictures that differ on purpose

- **Word selection.** In landscape, moving right twice and left once can
  leave nearby letters partly erased in CrossPoint. Crust redraws the current
  selection to restore the letters.
- **Image hints and dictionary overlays.** An earlier font scan could miss
  these labels. Crust includes them so they use the selected SD-card UI font
  when it has the glyphs.
- **Text Settings.** The X3 preview now prepares the sample in display order.
  This restores missing preview text in Arabic, Persian, Hebrew and Kazakh.

## Indic text

- **A font whose lookups nest eight levels deep is drawn.** In an OpenType font one
  lookup can start another one, and both firmwares allow eight levels. In the
  emulator CrossPoint 2.1.0 restarts on the X3 and X4 with a font that uses all of
  them, because each level needs stack. Crust needs no stack for them and joins the
  letters (`indic-deep` in `test/ui_screens/screens.json`). The Noto download fonts
  use two levels at most. This is so since 2.1.0-crust.8. In 2.1.0-crust.6 and
  2.1.0-crust.7, Crust on the X3 and X4 did not join letters with a font that
  nests three to eight levels deep.
- **A font with a damaged character map does not stop the reader.** With exactly
  2,147,483,648 groups in a character map of format 12 or 13, the search in
  CrossPoint 2.1.0 (`Face::nominalGlyph` in `lib/OtShaper/OtFace.cpp`) computes a
  number that does not fit, and the reader can hang. 2.1.0-crust.7 had the same
  code. Since 2.1.0-crust.8, Crust finds no letter in such
  a map and draws the text with letters that are not joined
  (`a_font_with_two_to_the_31_groups_returns` in `test/shape_diff/tests/service.rs`).
- **Pages that an older Crust stored are not shaped again.** Up to
  2.1.0-crust.5, Crust had the three defects below. A chapter that was laid out
  before the update is read from its stored pages, so its letters can still stay
  apart, or a Marathi or Nepali book can show the default Devanagari forms of
  the font. **Delete Book Cache** in the Reader Menu lays the book out again.
  The stored pages do not record the language, as in CrossPoint
  (`rust/crates/xp-core/src/section/mod.rs` lines 8 to 14).
- **The first use of an Indic `.cpfont` font overwrites the "spiffs" flash
  partition** on boards without external RAM. This is as in CrossPoint 2.1.0,
  but 2.1.0-crust.5 and older never used that partition. Crust and CrossPoint keep
  no other data there. If another firmware left a SPIFFS file system in it, that
  file system is lost. The reader does not ask first: a slot without the
  mark of the font copy counts as empty (`lib/EpdFont/FlashBlobCache.cpp`
  line 190). Without an Indic text in such a font, nothing is written.
- **A book that mixes three or more styles with large shaping tables prepares
  its fonts more often** than in CrossPoint 2.1.0: 19 times against 15 for the
  first page of the emulator case `indic-large-font`. Both keep the tables of at
  most two fonts. CrossPoint also keeps the shaped words of a paragraph while it
  lays the paragraph out, and Crust does not. The time was not measured.

Three defects of 2.1.0-crust.1 to 2.1.0-crust.5 are repaired in 2.1.0-crust.6:

- **Letters were not joined with most Indic fonts** on boards without external
  RAM, because Crust refused a shaping table larger than 16 KB. Crust now copies
  the shaping tables of a `.cpfont` file to the "spiffs" flash partition and
  reads them there, as CrossPoint does (`lib/EpdFont/FlashBlobCache.cpp`,
  `src/FontShaping.cpp`). The partition has the same format, so each
  firmware can use what the other one stored.
- **Indic titles and file names showed as question marks (�)** when **UI Font**
  was **Default** and the reading font was an Indic `.cpfont` family. Crust now
  loads the 8, 10 and 12 pt files of that family for interface text, as
  CrossPoint does (`FALLBACK_PROBES` in
  `rust/crates/xp-core/src/sdfont/control.rs` line 418).
- **The language of the book was not used for shaping.** Crust now gives it to
  the shaper before it lays out a chapter, as CrossPoint does
  (`rust/crates/xp-ffi/src/app/epub/section_owner/lifecycle.rs` line 546).

One more is repaired in 2.1.0-crust.7:

- **Lists and chapter layout were slower with an Indic `.cpfont` font.** Crust
  prepared the font again for each text in a list, and at each change between
  regular and bold in a chapter. It now keeps up to eight prepared fonts between
  texts (`MAX_KEPT` in `rust/crates/xp-shape/src/service.rs`), about 7.6 KB of
  memory in total.
  It frees them when memory is short, when the reading or interface font changes
  and before a file transfer. CrossPoint 2.1.0 frees each face and forgets its
  cached runs when the font destroys its shaper (see the [reference destructor](../test/shaper_reference/ComplexShaper.cpp#L559)).
  Measured on one X3 on 2026-12-25:

  | Step | 2.1.0-crust.6 | 2.1.0-crust.7 |
  | --- | ---: | ---: |
  | One move in a list of Hindi names (Noto Sans Devanagari) | 1,330.5 ms | 483.5 ms |
  | One move in a list of Telugu names | 935 ms | 479 ms |
  | One move in a list of Latin names | 461.5 ms | 462 ms |
  | First page of a Hindi test chapter without a book cache | 6,877 ms | 5,628 ms |

  The columns are development builds with the font code of these releases.
  CrossPoint 2.1.0 took 482 ms for the Hindi list on the same day. Its chapter
  time was measured in another way, so it is not in the table. In the emulator,
  the layout of a six-page Hindi chapter takes 533 ms in Crust and 546 ms in
  CrossPoint 2.1.0 on the X3.

The emulator cases `indic-*` have the same pixels as CrossPoint 2.1.0 on the X3
and X4: file lists, pages and a word selection in five scripts. The case
`indic-list` also fails when a move in the list prepares a font again.

## Plugin catalog when memory runs out

CrossPoint restarts the device when it runs out of memory while it copies
the texts of a plugin screen. Crust shows the memory error message instead,
and the plugin catalog stays usable. This happens in two places:

- when the plugin list, a list of feeds, a page of results or a sign-in
  code is copied for display;
- when the author, source and version lines of an item's details are
  prepared.

Back and Retry work as they do on the other catalog error messages.

Since 20 December 2026 the plugin catalog also shows "Memory error" where
running out of memory used to look like another result. Before, a failed
allocation could show "Not signed in" (the saved token could not be read),
"Sign-in failed" (the new token could not be saved), "Plugin manifest
invalid", a feed, parse or download error, or a plugin, row, README or
detail line that was simply missing. A book could also be saved in the root
folder when its folder could not be checked. CrossPoint restarts the device
at all these points. Saved tokens are read, written and sent as before.
After a step has run out of memory, Crust does not start a password sign-in
or a download in the same action.

Four more cases now show "Memory error". A password
sign-in whose new token cannot be put into the token file text used to end
as "Not signed in"; nothing is written and the new token is not used. A
plugin whose event subscriptions cannot be decoded used to lose its events
silently; its events stay off until the plugin list is opened again. A
status line ("Checking Wi-Fi", "Loading" or the download title) that cannot
be copied used to stay unchanged; the step does not start. A bundle
download now reserves the memory for all of its final moves before the
first one, so running out of memory there moves no file. Before, the files
moved first kept their new version. A storage failure in the middle of the
moves still leaves the files moved before it, as in CrossPoint.

The Rust places, under `rust/crates/xp-ffi/src/`:

- each step notes a failed allocation in `ContextVars::memory`
  (`plugin/catalog/template.rs` line 9) or in the device HAL
  (`app/catalog/plugins/binding/device.rs` line 98);
- `app/catalog/plugins/binding/screen.rs` shows the message in `show`
  (line 573), `copied` (line 584), `run` (lines 608 and 652) and
  `auth_failed` (line 1003), and for the README path at line 801;
- `xp_plugin_save_token` (`plugin.rs`) returns `XpPluginTokenSave`, which
  tells a saved token, a storage failure and an allocation failure apart.
  The C++ `pluginhttp::saveTokenToFile` still returns true only for a
  saved token.

## Settings web page when memory runs out

CrossPoint restarts the device when it runs out of memory while it prepares
the list of settings for the web settings page. Crust answers with the error
"Out of memory" (status 503), and the page shows it. This is the same when
the page loads the settings and when it saves them. No setting is changed or
saved, and the device keeps running (`rust/crates/xp-ffi/src/web/config.rs`; the
test is in [`test/settings_table`](../test/settings_table/)). This is so since
2.1.0-crust.8. Before, the page was empty, or a save changed nothing and still
reported success.

## Opening catalog details when memory runs out

On both OPDS and plugin catalogs, Crust shows "Memory error" if it cannot
open Details or the full description. Earlier builds reloaded the OPDS
feed or left the plugin list unchanged. A failed description closes
Details. No download starts. Back and Retry use the catalog's usual
error screen. The message uses the built-in translation even if there is
no space to copy an error message.

The OPDS browser also reports memory failures while loading the feed,
preparing a search, copying a status or a truncation notice, fetching
publication data or a cover, and preparing a download or license request.
A missing or invalid publication can still use the list entry. A missing
cover can still show the placeholder.

The plugin catalog reports failures to create the browse client, open a
list notice, confirm removal, open a README or start the Hub installer.
The OPDS server list and editor show "Memory error" in the heading if
they cannot launch a child or copy an edit. KOReader settings show the
message on the affected row if the header, keyboard or account screen
cannot be created. If the Wi-Fi picker cannot open during sign-in, the
account screen shows the message instead of waiting.

## Measurements during development

These comparisons used different builds. They do not predict the speed
or size of a future release.

### 2.1.0-crust.9 against 2.1.0-crust.8 in the X3 emulator

We compared the 2.1.0-crust.9 release candidate with 2.1.0-crust.8.
In 2,365 of 2,437 cases, both the pictures and the entire sequence sent
to the display matched. Of 6,444 requested pictures, 6,363 matched exactly.
We compared 666,879 display records from crust.8 with 667,031 from the
candidate. Of these, 665,750 matched at the same position within a case.
An extra refresh can shift many later records. These totals count each
case once.

The differences included the following changes.

- QR codes now carry the full text. This also changes codes behind sleep
  pictures and in plugin messages.
- In dark mode, Home keeps the original shades of book covers. With an
  interface font from the SD card, Home paints the background while the
  covers load.
- In the Home, reader and Settings scenes we tested, a full-screen
  transparent sleep picture now keeps the page visible underneath.
  The reader sends the picture in smaller parts. In a separate test,
  illustrations in landscape kept their shades behind the sleep picture
  in dark mode.
- When Crust cannot keep the Library or crash screen, it shows the default
  sleep screen. Previously the picture could appear over a blank page.
  If a temporary memory request fails once, Crust can retry in smaller
  parts and still show the picture.
- The first use of a transparent PNG can save a 156,852-byte copy on the
  card for later sleeps. This can raise temporary memory use. The first
  full-screen conversion reads the image in three passes to leave more
  memory free.
- The affected X3 panel now shows the measured battery level. None of
  the new daily tests showed 100% in place of 80%.
- Clocks, generated file names and the timing of a sync update can vary.
  We saw the same sync display sequences on crust.8.

We measured free memory in bytes in portrait and light mode with the
standard test data.

| Screen | crust.8 | crust.9 candidate |
|---|---:|---:|
| Home | 202,880 | 203,316 |
| Library | 197,932 | 200,044 |
| Reader page | 199,880 | 200,316 |
| Settings | 202,972 | 203,408 |
| File Transfer with Wi-Fi | 148,004 | 148,440 |

Across all attempts, one of 8,464 memory checks flagged corruption on
crust.8 and none of 8,543 did on the candidate. These emulator results
do not cover the X4, other boards, physical readers, every sleep and wake
combination, or the two later repairs for touch controls and font loading.

We then compared the candidate with a build that included the
[touchscreen Library repair](#opening-the-library) and the
[font loading repair](#truetype-fonts-on-the-sd-card). In 1,097 X3 emulator
cases, all 2,775 pictures, 305,205 display records and 17,583 refreshes
matched. In the 992 offline cases, free memory and the largest free block
matched at all 2,416 checks. All 1,009 offline peaks also matched. We
recorded memory use in the 105 network cases separately because it can
vary between runs. The X3 has no touchscreen and does not load TTF files.

### 2.1.0-crust.10 against 2.1.0-crust.9 in the X3 emulator

We compared test builds of 2.1.0-crust.9 and the 2.1.0-crust.10 candidate.
The figures for pictures and display records use the first run of each
case on each build.

On the X3, both the pictures and the entire sequence sent to the display
matched in **1,824 of 2,544 cases**. Of 6,650 pictures, 5,994 matched
exactly. We counted 702,097 display records in 2.1.0-crust.9 and 701,863
in the candidate. Of these, 694,577 matched at the same position. A change
to one refresh can shift all the records that follow it. The number of
refreshes fell from 40,170 to 40,143.

In the X4 emulator, both the pictures and the display sequence matched
in 85 of 122 cases, and 668 of 720 pictures matched exactly.

Together, the two emulators showed differences in 757 cases (720 on the
X3 and 37 on the X4). The changes below account for all of them. Some
cases showed more than one change.

| Change | Cases |
|---|---:|
| Button labels in landscape | 356 |
| Battery and clock on the empty RoundedRaff Home screen | 255 |
| Confirmation boxes and option lists | 181 |
| Keys in **Go to %** | 35 |
| **Select** after a dictionary lookup | 16 |
| **Transparent** sleep in the Library | 11 |
| “AM” and “PM” in the status preview with a menu font from the SD card | 8 |
| **Transparent** sleep in **Text Settings** | 5 |
| **Back** on the two reader error pages | 3 |
| First long press in Bookmarks and Clippings with a menu font from the SD card | 2 |
| Reader menu behind the sleep picture with a menu font from the SD card | 2 |
| Font download progress | 1 |

In eight other cases with Indic text, only the saved chapter layout
on the SD card changed. The pictures and display records matched.

Some files also differed between runs of the same build. Plugin events
include a random ID and a time. Once we left those values out, the plugin
messages matched in all 184 cases. Other differences came from the times
in reading sessions, clippings and the vocabulary list, the time since
startup in screenshot names and the position of files on the card.

**Memory.** We measured free memory at the same screens in portrait
orientation and light mode. These figures are in bytes.

| Screen | 2.1.0-crust.9 | 2.1.0-crust.10 candidate |
|---|---:|---:|
| Home | 203,316 | 203,332 |
| Library | 200,044 | 200,060 |
| Reader page | 200,316 | 200,332 |
| Settings | 203,408 | 203,424 |
| File Transfer with Wi-Fi | 148,440 | 148,456 |

Some changes used more memory while they ran. Peak use is the most
memory in use at any time during a test. Free memory is what was left
at a screen where we took a reading. The table gives the changes from
2.1.0-crust.9 in bytes. A dash means we report no figure for that column.

| Change | Cases | Increase in peak use | Decrease in free memory |
|---|---:|---:|---:|
| **Transparent** sleep in the Library | 11 | 7,104 to 17,880 (19,836 with RoundedRaff) | — |
| **Transparent** sleep in **Text Settings** | 5 | 23,404 to 87,648 | — |
| Button labels in landscape | 36 | 436 to 1,028 | 288 to 1,004 |
| “AM” and “PM” in the status preview | 8 | 512 (628 with RoundedRaff) | — |
| First long press in Bookmarks and Clippings with a menu font from the SD card | 2 (one per model) | 444 to 512 | 396 to 3,000 |
| Reader menu behind the sleep picture | 2 | — | 360 to 392 |

The largest increase came with a full-screen PNG when we put the reader
to sleep from **Text Settings**. Peak use rose from 96,764 to 184,412
bytes. The lowest free memory reading fell from 152,824 to 62,908 bytes.
When we put the reader to sleep from a book page with the same kind of
picture, peak use was already 209,052 bytes on both builds.

We ran 483 cases three times on each build, including every network case.
In five network cases, one of the three runs on the candidate still held
a received packet at the time of the reading (412 to 5,864 bytes). We
also found the packet at other times in 2.1.0-crust.9. None of the 9,540
memory checks on each build reported a corrupt memory pool.

### 2.1.0-crust.11 against 2.1.0-crust.10 in the X3 emulator

We compared test builds of 2.1.0-crust.10 and the 2.1.0-crust.11 candidate.
We counted the first run of each case on each build.

On the X3, both the pictures and the entire sequence sent to the display
matched in **2,559 of 2,576 cases**. Of 6,794 pictures, 6,773 matched
exactly. Each build sent 713,350 display records and made 40,812
refreshes. Of the records, 713,184 matched at the same position.

In the X4 emulator, both the pictures and the display sequence matched
in **226 of 228 cases**. Of 942 pictures, 936 matched exactly. Each
build sent 197,944 display records and made 3,662 refreshes. Of the
records, 197,878 matched at the same position.

The pictures or the display sequence differed in 19 cases.

| What differed | X3 cases | X4 cases | Total |
|---|---:|---:|---:|
| The two **Time Zone** labels for Los Angeles and Phoenix / Vancouver | 14 | 2 | 16 |
| The port number of the test server shown on screen | 3 | 0 | 3 |

When we repeated the three tests with the same port number, the
pictures and the entire display sequence matched.

In two other cases, one EPUB and one XTC book, 2.1.0-crust.10 replaced
a saved reading position it could not read. The candidate kept the file
in both cases. In 70 cases the candidate made extra directory reads
before saving a position. The writes in those cases matched.

Clock readings, file times and screenshot names could vary between
runs of the same build. The timing of network traffic also affected
how much memory was free when we measured it.

In the X3 emulator, the time from **Confirm** to the first complete
refresh in Files rose by 27 ms for a folder of 1,000 empty files and
83 ms for 3,000 (median of three runs per build and folder).

### Step 53 in the X3 emulator

On 27 December 2026 we compared the step 53 release build
(`55c3dc93a`) with the published CrossPoint 2.1.0 image. The Crust X3/X4
image was **5,137,264 bytes**, **309,696 bytes smaller** than CrossPoint's
5,446,960 bytes. Step 53 has not been released.

The times below are averages of two runs in the X3 emulator. We measured
from the button press through the last panel refresh. We have no device
timings for this comparison.

| Action | Crust step 53 | CrossPoint 2.1.0 |
|---|---:|---:|
| Open an EPUB with an empty cache | 4,288.1 ms | 4,398.9 ms |
| Turn the page in that EPUB | 953.1 ms | 1,135.7 ms |
| Reopen the saved page | 3,318.7 ms | 3,466.1 ms |
| Open a JPEG | 4,238.2 ms | 5,149.6 ms |
| Turn a gray XTC page, 480 × 800 | 2,159.9 ms | 2,018.6 ms |
| Turn a gray XTC page, 528 × 792 | 989.7 ms | 1,817.6 ms |

The **480 × 800** page needed resizing. Crust took 141.3 ms longer and
started 30 card reads for the turn, against 7 in CrossPoint. On the
**528 × 792** page, which fit the screen, Crust was faster despite
starting 32 reads against 7. The counts tell us how often a read
started. They do not tell us how many sectors were read or explain the
timing difference.

For **Home, Files, Library and the keyboard**, the tests did not establish
which was faster. We required the two time ranges to be separated by
more than both 30 ms and 1% of the slower mean. We excluded
[Transparent sleep](#transparent-sleep-with-wi-fi-on) because the screens
differed.

### X3 and X4 image size, 2026-12-21

The Crust 2.1.0-crust.2 X3/X4 release image (`crust-2.1.0-crust.2-x3-x4.bin`)
was **5,726,368 bytes**. The Crust 2.1.0-crust.1 release image was
**5,805,728 bytes**. The CrossPoint 2.1.0 release image was **5,446,960 bytes**.
The application slot is 6,553,600 bytes (`partitions.csv`). The images use
87.4% of the slot for Crust 2.1.0-crust.2, 88.6% for Crust 2.1.0-crust.1
and 83.1% for CrossPoint 2.1.0.

Later release images are **5,726,992 bytes** for Crust 2.1.0-crust.3 (87.4% of
the slot), **5,742,016 bytes** for Crust 2.1.0-crust.4 (87.6%),
**5,747,056 bytes** for Crust 2.1.0-crust.5 (87.7%),
**5,750,288 bytes** for Crust 2.1.0-crust.6 (87.7%),
**5,751,792 bytes** for Crust 2.1.0-crust.7 (87.8%) and
**5,744,624 bytes** for Crust 2.1.0-crust.8 (87.7%). The sizes since 2.1.0-crust.5
are of builds on a Mac. A published file is built on Linux and can differ by a few
hundred bytes: for 2.1.0-crust.7 it has 5,751,616 bytes.

### X3 and X4 image size for 2.1.0-crust.9

The X3/X4 release image for 2.1.0-crust.9 is **5,147,696 bytes** on a Mac,
down from 5,744,624 bytes for 2.1.0-crust.8. The published CrossPoint
2.1.0 image is 5,446,960 bytes.

### X3 and X4 image size for 2.1.0-crust.10

Built on a Mac, the X3/X4 release image for 2.1.0-crust.10 takes
**5,158,656 bytes**, up 10,960 bytes from 5,147,696 for 2.1.0-crust.9.
Both use 65,652 bytes of static RAM. The published CrossPoint 2.1.0
image takes 5,446,960 bytes.

An internal check accounts for 7,648 bytes of the increase. The release
image grew from 5,151,360 to 5,159,008 bytes when we added it. The other
changes together added 3,312 bytes.

If a task asks to change the same part of the application’s state twice
before it finishes the first change, the firmware now stops and restarts.
It normally shows **System Crash**. Before, the result was undefined.
We know of no way for a person to trigger this.

### X3 and X4 image size for 2.1.0-crust.11

Built on a Mac, the X3/X4 release image for 2.1.0-crust.11 takes
**5,159,904 bytes**, up 1,248 bytes from 5,158,656 for
2.1.0-crust.10. The Rust part grew by 1,414 bytes and the rest of the
image shrank by 166 bytes. Static RAM use rose from 65,652 to 65,676
bytes. The extra 24 bytes let the reader keep a separate record for
each paired Bluetooth remote.

### Idle work in the X3 emulator

In development builds tested at step 72 in the X3 emulator, the idle
reader went from 3,532,354 to 2,857,770 instructions per second of
emulated time, a drop of 19.1%.

### First layout and drawing

These tests counted instructions in the X3 emulator during development of
2.1.0-crust.9. Each compares Crust builds before and after a change. The percentages
do not measure how long a page takes to appear on a reader.

- **Hyphenation.** Crust packs the same rules for 11 languages into smaller
  tables. The first layout of the opening chapter of the public
  [test book](../test/epubs/test_reader_rendering_matrix.epub) took 0.781%
  more instructions. In a separate test with 69 long words on one page,
  the increase was 1.8%. The pictures and saved layout matched. Turning
  to pages already laid out did not run the hyphenation code.
- **Built-in Noto fonts.** Drawing a dense page of English text and digits
  for the first time took 1.28% more instructions. Two page turns with
  saved layouts took 5.43% and 11.92% fewer instructions. These counts
  exclude instructions spent waiting for the timer and the display bus.

### Opening pictures on the X3 in 2.1.0-crust.10

The picture viewer draws the button guides in strips. It now skips rounded
corners outside the strip it is drawing. Crust still redraws the Files list
behind the loading message.

On one X3, opening a 128 × 96 BMP took 4,171 ms, down from 4,223 ms.
A PNG of the same size took 1,540 ms, down from 1,558 ms. CrossPoint
2.1.0 was still faster in the same test, at 4,013 ms for the BMP and
1,422 ms for the PNG. The pictures looked the same in all three builds.

These are medians of three rounds with serial control enabled on
CrossPoint and on Crust development builds before and after the change.
We opened each picture from Files in a folder with eight entries and
timed it from when the reader accepted the button press to the last
refresh. The table below is from an earlier test, before this change.

### X3 memory and speed, 2026-12-28

We tested CrossPoint 2.1.0 (`67cd59b8e`) and Crust 2.1.0-crust.9
(`bebddf031`) on one Xteink X3 with a UC8253 panel, the same SD card,
English and the default UI font. Both were development builds with
serial control enabled. The times do not predict release performance.
We rebuilt CrossPoint for this test. Its image differed from the one
used on 21 December, so compare the two builds within each table.

We checked the activity log and page numbers before comparing times.
Both builds took the same route in each pair. The log showed
`Home` → `SettingsList` → `Settings` on the way to Display and
`OpdsServerList` → `OpdsSettings` → `KeyboardEntry` for the name field.
Both entered `Library` and `FileBrowser` from Home. From Files, both
entered `BmpViewer` for each picture, `XtcReader` for pages 3 → 2 → 3
and `EpubReader` for both opens. The BMP and PNG appeared correctly
in all three pairs. On 21 December the PNG timing for Crust ended at
an error screen.

Each cell gives the median (minimum–maximum) across boots. We alternated
builds for three full rounds each, then repeated the steps through
Display twice more. Boot, entering Settings, moving down to Display,
opening Display and the Home and Settings memory readings have five
samples per build. All other rows have three. We subtract the CrossPoint
median from the Crust median and use CrossPoint as the base for percentages.
A negative time difference favours Crust. “Within noise” means the ranges
overlap or the median times differ by less than 10 ms.

The device measured from acceptance of an 80 ms button press to the
last panel refresh, including grayscale passes. This excludes host time,
screenshots and cleanup after the refresh. Boot runs from reset to the
end of the fifth refresh, when Home first finished drawing. The two
Wi-Fi rows use the first and last refreshes after opening Wi-Fi Networks.
The second includes the scan. We did not select a network during the test.

Both EPUB opens started on page 1 of chapter 1. The warm open used
a saved layout. After Delete Book Cache, the cold open rebuilt the
book index and layout. The separate layout time runs from the section
cache miss to the page render log entry. After six warm-up turns, we
took the median of the next six turns (page 7 to page 13) on each boot.
We cancelled the orientation picker without changing the setting and
checked page 1 after each chapter jump.

| Measurement (ms) | CrossPoint 2.1.0 | Crust 2.1.0-crust.9 | Difference (ms) | Difference (%) | Result |
|---|---:|---:|---:|---:|---|
| Boot to first Home paint | 4,453 (4,453–4,455) | 4,489 (4,487–4,495) | 36 | +0.8% | slower |
| Home → Settings | 542 (541–543) | 532 (532–532) | -10 | -1.8% | faster |
| Settings down to Display | 530 (529–530) | 466 (466–466) | -64 | -12.1% | faster |
| Open Display | 561 (561–562) | 555 (555–555) | -6 | -1.1% | within noise |
| Settings → Home | 547 (547–547) | 542 (542–542) | -5 | -0.9% | within noise |
| Open Connectivity | 542 (542–542) | 531 (531–531) | -11 | -2.0% | faster |
| Open OPDS servers | 544 (544–545) | 543 (542–544) | -1 | -0.2% | within noise |
| Open Add Server | 544 (543–544) | 540 (540–540) | -4 | -0.7% | within noise |
| Open name keyboard | 560 (560–561) | 582 (582–583) | 22 | +3.9% | slower |
| Move one key right | 475 (474–476) | 476 (476–477) | 1 | +0.2% | within noise |
| Home → Library | 726 (725–726) | 778 (777–782) | 52 | +7.2% | slower |
| Library tabs → list | 503 (502–503) | 505 (505–505) | 2 | +0.4% | within noise |
| Library down one row | 504 (503–504) | 501 (501–501) | -3 | -0.6% | within noise |
| Home → Files | 648 (648–649) | 707 (703–708) | 59 | +9.1% | slower |
| Files down one row | 508 (508–509) | 500 (500–500) | -8 | -1.6% | within noise |
| Open a test folder | 555 (555–555) | 561 (560–561) | 6 | +1.1% | within noise |
| Folder down one row | 468 (468–468) | 448 (448–448) | -20 | -4.3% | faster |
| Open a BMP image | 4,012 (4,012–4,012) | 4,219 (4,219–4,220) | 207 | +5.2% | slower |
| Open a 128 × 96 PNG | 1,415 (1,415–1,416) | 1,557 (1,556–1,557) | 142 | +10.0% | slower |
| Open XTC at page 3 | 2,496 (2,496–2,497) | 2,360 (2,360–2,361) | -136 | -5.4% | faster |
| XTC 3 → 2 | 574 (574–574) | 459 (459–460) | -115 | -20.0% | faster |
| XTC 2 → 3 | 576 (576–576) | 460 (460–460) | -116 | -20.1% | faster |
| Open EPUB warm | 3,409 (3,404–3,416) | 3,286 (3,283–3,289) | -123 | -3.6% | faster |
| Delete book cache → Home | 2,231 (2,228–2,233) | 2,297 (2,284–2,297) | 66 | +3.0% | slower |
| Open EPUB cold | 4,477 (4,475–4,484) | 4,502 (4,499–4,511) | 25 | +0.6% | slower |
| Cold layout through render | 3,798 (3,797–3,800) | 3,767 (3,762–3,779) | -31 | -0.8% | faster |
| EPUB forward, six-turn median | 1,041 (1,029–1,048.5) | 935 (934–936.5) | -106 | -10.2% | faster |
| EPUB 13 → 12 | 1,097 (1,096–1,114) | 954 (954–954) | -143 | -13.0% | faster |
| Open reader menu | 561 (559–562) | 564 (564–566) | 3 | +0.5% | within noise |
| Open orientation picker | 528 (527–528) | 560 (560–560) | 32 | +6.1% | slower |
| Move to Landscape CW | 444 (443–444) | 459 (459–459) | 15 | +3.4% | slower |
| Open chapter list | 542 (541–542) | 534 (534–536) | -8 | -1.5% | within noise |
| Chapter 1 → 2 | 2,004 (2,003–2,007) | 1,955 (1,951–1,955) | -49 | -2.4% | faster |
| Chapter 2 → 1 | 3,300 (3,299–3,303) | 3,165 (3,163–3,166) | -135 | -4.1% | faster |
| Reader Back → Home | 666 (666–667) | 614 (614–615) | -52 | -7.8% | faster |
| Wi-Fi scanning paint | 681 (681–682) | 674 (670–676) | -7 | -1.0% | within noise |
| Wi-Fi first list paint | 3,092 (3,090–3,096) | 3,085 (3,084–3,087) | -7 | -0.2% | within noise |

We sampled the heap at Home, at the top level of Settings and on page 13
of the EPUB. The minimum is the lowest free heap since boot, including
earlier screens. The largest block is the largest allocation available
at the time of the sample.

| Measurement (B) | CrossPoint 2.1.0 | Crust 2.1.0-crust.9 | Difference (B) | Difference (%) | Result |
|---|---:|---:|---:|---:|---|
| Home free | 121,640 (121,640–121,640) | 194,268 (194,268–194,268) | 72,628 | +59.7% | more |
| Home minimum | 121,152 (121,152–121,152) | 173,288 (173,288–173,288) | 52,136 | +43.0% | more |
| Home largest block | 98,292 (98,292–98,292) | 114,676 (114,676–114,676) | 16,384 | +16.7% | more |
| Settings free | 136,952 (136,952–136,952) | 194,692 (194,692–194,692) | 57,740 | +42.2% | more |
| Settings minimum | 118,240 (118,240–118,240) | 173,288 (173,288–173,288) | 55,048 | +46.6% | more |
| Settings largest block | 114,676 (114,676–114,676) | 114,676 (114,676–114,676) | 0 | +0.0% | within noise |
| Reader free | 125,408 (125,408–125,840) | 183,008 (183,008–183,008) | 57,600 | +45.9% | more |
| Reader minimum | 56,404 (56,404–56,404) | 100,904 (100,904–100,904) | 44,500 | +78.9% | more |
| Reader largest block | 102,388 (102,388–102,388) | 114,676 (114,676–114,676) | 12,288 | +12.0% | more |

### X3 memory and speed, 2026-12-21

These numbers come from one Xteink X3 with a UC8253 panel, the default UI
font and English. CrossPoint 2.1.0 (`67cd59b8e`) is compared with Crust
2.1.0-crust.2 (`b25332463`). Both sides were instrumented development
builds, so the times do not predict release performance.

Time is device-side: each row starts at the accepted input (an 80 ms
logical press) and ends at the last panel refresh for the destination,
including grayscale passes. Host timing, screenshots and post-refresh
cleanup are not added. Each cell gives the median (minimum–maximum) across
boots. Boot, Home and Settings memory, entering Settings, moving down and
opening Display use five rounds per side; all other rows use three. A
negative timing difference favours Crust. "Within noise" means overlapping
ranges or a median gap below 10 ms.

| Measurement (ms) | CrossPoint 2.1.0 | Crust 2.1.0-crust.2 | Difference (ms) | Difference (%) | Result |
|---|---:|---:|---:|---:|---|
| Boot to first Home paint | 4,450 (4,449–4,451) | 4,498 (4,498–4,502) | 48 | +1.1% | slower |
| Home → Settings | 543 (542–604) | 534 (534–535) | -9 | -1.7% | within noise |
| Settings down to Display | 529 (529–530) | 468 (468–469) | -61 | -11.5% | faster |
| Open Display | 562 (562–563) | 562 (561–562) | 0 | +0.0% | within noise |
| Settings → Home | 549 (549–550) | 546 (546–547) | -3 | -0.5% | within noise |
| Open Connectivity | 541 (541–542) | 536 (534–537) | -5 | -0.9% | within noise |
| Open OPDS servers | 545 (544–545) | 553 (553–557) | 8 | +1.5% | within noise |
| Open Add Server | 545 (545–545) | 551 (550–551) | 6 | +1.1% | within noise |
| Open name keyboard | 556 (555–556) | 587 (587–587) | 31 | +5.6% | slower |
| Move one key right | 472 (472–473) | 477 (477–477) | 5 | +1.1% | within noise |
| Home → Library | 638 (638–641) | 710 (707–710) | 72 | +11.3% | slower |
| Library tabs → list | 498 (495–498) | 504 (500–504) | 6 | +1.2% | within noise |
| Library down one row | 495 (493–496) | 497 (497–497) | 2 | +0.4% | within noise |
| Home → Files | 638 (636–640) | 712 (711–713) | 74 | +11.6% | slower |
| Files down one row | 509 (508–509) | 507 (507–507) | -2 | -0.4% | within noise |
| Open a test folder | 555 (555–561) | 569 (569–570) | 14 | +2.5% | slower |
| Folder down one row | 467 (467–468) | 452 (451–453) | -15 | -3.2% | faster |
| Open a BMP image | 4,013 (4,013–4,013) | 4,224 (4,215–4,224) | 211 | +5.3% | slower |
| Attempt a 128 × 96 PNG † | 1,417 (1,416–1,417) | 3,300 (3,300–3,301) | — | — | different outcome |
| Open XTC at page 3 | 2,483 (2,483–2,484) | 2,364 (2,363–2,370) | -119 | -4.8% | faster |
| XTC 3 → 2 | 573 (573–573) | 476 (476–476) | -97 | -16.9% | faster |
| XTC 2 → 3 | 575 (575–575) | 477 (475–477) | -98 | -17.0% | faster |
| Open EPUB warm | 3,393 (3,391–3,394) | 3,278 (3,278–3,279) | -115 | -3.4% | faster |
| Delete book cache → Home | 2,224 (2,214–2,224) | 2,303 (2,292–2,316) | 79 | +3.6% | slower |
| Open EPUB cold | 4,486 (4,482–4,494) | 4,537 (4,534–4,542) | 51 | +1.1% | slower |
| Cold layout through render | 3,805 (3,799–3,807) | 3,789 (3,786–3,793) | -16 | -0.4% | faster |
| EPUB forward, six-turn median | 1,047.5 (1,046.5–1,047.5) | 942.5 (942.5–943) | -105 | -10.0% | faster |
| EPUB 13 → 12 | 1,113 (1,111–1,114) | 961 (958–962) | -152 | -13.7% | faster |
| Open reader menu | 562 (561–563) | 568 (568–568) | 6 | +1.1% | within noise |
| Open orientation picker | 527 (527–527) | 575 (574–576) | 48 | +9.1% | slower |
| Move to Landscape CW | 443 (443–443) | 466 (465–467) | 23 | +5.2% | slower |
| Open chapter list | 545 (542–545) | 545 (544–546) | 0 | +0.0% | within noise |
| Chapter 1 → 2 | 2,010 (2,007–2,019) | 1,977 (1,975–1,989) | -33 | -1.6% | faster |
| Chapter 2 → 1 | 3,296 (3,294–3,299) | 3,177 (3,177–3,178) | -119 | -3.6% | faster |
| Reader Back → Home | 659 (658–663) | 594 (593–594) | -65 | -9.9% | faster |
| Wi-Fi scanning paint | 682 (682–682) | 686 (685–687) | 4 | +0.6% | within noise |
| Wi-Fi first list paint | 3,091 (3,087–3,095) | 3,101 (3,093–3,104) | 10 | +0.3% | within noise |

† CrossPoint painted the 128 × 96 image. Crust painted "Cannot open file"
with an IMG cache write error at row 96. The separate BMP opened in the
viewer on both sides. The failure was a defect in the viewer, fixed in
`c4970816a`; the Crust time in that row is the time to the error screen.

| Measurement (B) | CrossPoint 2.1.0 | Crust 2.1.0-crust.2 | Difference (B) | Difference (%) | Result |
|---|---:|---:|---:|---:|---|
| Home free | 120,288 (120,288–120,288) | 195,136 (195,136–195,136) | 74,848 | +62.2% | more |
| Home minimum | 119,796 (119,796–119,796) | 174,156 (174,156–174,156) | 54,360 | +45.4% | more |
| Home largest block | 98,292 (98,292–98,292) | 114,676 (114,676–114,676) | 16,384 | +16.7% | more |
| Settings free | 135,600 (135,600–135,600) | 195,560 (195,560–195,560) | 59,960 | +44.2% | more |
| Settings minimum | 116,888 (116,888–116,888) | 174,156 (174,156–174,156) | 57,268 | +49.0% | more |
| Settings largest block | 114,676 (114,676–114,676) | 114,676 (114,676–114,676) | 0 | +0.0% | within noise |
| Reader free | 124,636 (124,636–124,636) | 183,576 (183,576–183,576) | 58,940 | +47.3% | more |
| Reader minimum | 56,436 (56,436–56,436) | 90,408 (90,408–90,408) | 33,972 | +60.2% | more |
| Reader largest block | 102,388 (102,388–102,388) | 114,676 (114,676–114,676) | 12,288 | +12.0% | more |

Since 2.1.0-crust.4, the render task stack on ESP32-C3 boards is 10,240 bytes
instead of 8,192. About 2 KB less heap is therefore free than in 2.1.0-crust.3
(usually 2,032 bytes, measured in the emulator). The table above does not
include this change.

### Change from 2.1.0-crust.1 to 2.1.0-crust.2

The 21 December run also compared Crust 2.1.0-crust.1 with Crust
2.1.0-crust.2 on the same route with three alternating pairs. The table
lists the rows marked faster, slower or more, plus the forward EPUB turn
and boot. Differences are .2 minus .1, as a percentage of .1.

| Measurement | Crust 2.1.0-crust.1 | Crust 2.1.0-crust.2 | Difference | Difference (%) | Result |
|---|---:|---:|---:|---:|---|
| Boot to first Home paint (ms) | 4,496 (4,494–4,501) | 4,501 (4,498–4,501) | 5 | +0.1% | within noise |
| Open name keyboard (ms) | 625 (625–627) | 587 (587–588) | -38 | -6.1% | faster |
| Move one key right (ms) | 514 (513–515) | 477 (477–478) | -37 | -7.2% | faster |
| Home → Files (ms) | 728 (727–729) | 713 (712–713) | -15 | -2.1% | faster |
| Open a BMP image (ms) | 4,213 (4,213–4,213) | 4,225 (4,224–4,226) | 12 | +0.3% | slower |
| XTC 3 → 2 (ms) | 465 (465–466) | 476 (476–493) | 11 | +2.4% | slower |
| XTC 2 → 3 (ms) | 465 (465–466) | 477 (477–477) | 12 | +2.6% | slower |
| EPUB forward, six-turn median (ms) | 940.5 (939–941.5) | 942.5 (942–943) | 2 | +0.2% | within noise |
| Home free (B) | 190,036 (190,036–190,036) | 195,136 (195,136–195,136) | 5,100 | +2.7% | more |
| Home minimum (B) | 169,056 (169,056–169,056) | 174,156 (174,156–174,156) | 5,100 | +3.0% | more |
| Settings free (B) | 190,468 (190,468–190,468) | 195,560 (195,560–195,560) | 5,092 | +2.7% | more |
| Settings minimum (B) | 169,056 (169,056–169,056) | 174,156 (174,156–174,156) | 5,100 | +3.0% | more |
| Reader free (B) | 178,380 (178,336–178,380) | 183,584 (183,576–183,608) | 5,204 | +2.9% | more |
| Reader minimum (B) | 88,972 (85,240–88,972) | 90,416 (90,408–91,140) | 1,444 | +1.6% | more |

### X3 and X4 image size, 2026-12-15

The shared Crust release build made locally at `8cdc1d72` was **5,800,512 bytes**.
The CrossPoint 2.1.0 release image (`67cd59b8`) was **5,446,960 bytes**.
Crust was **353,552 bytes larger**. Much of the extra code prepares and
redraws screens in place of the framebuffer.

### X3 memory and speed, 2026-12-14

These are medians from three rounds on one X3 with a UC8253 panel.
Both builds used the same serial instrumentation. The CrossPoint build
predates 2.1.0. Times include the panel refresh. Menu actions varied
by 60–120 ms between runs.

| Measurement | CrossPoint `5937ec3a` | Crust `017876ca` |
| --- | ---: | ---: |
| Free heap at Home | 117,392 bytes | 180,652 bytes |
| Free heap in the reader | 101,044 bytes | 154,372 bytes |
| Largest free block in the reader | 86,004 bytes | 114,676 bytes |
| Turn a page of antialiased text after reading has started | 1,076 ms | 973 ms |
| Open the grayscale image viewer | 8,491 ms | 5,350 ms |
| Boot to Home | 4,521 ms | 4,586 ms |
| Open the keyboard | 634 ms | 740 ms |
| Open the Settings picker | 612 ms | 692 ms |

With an SD-card UI font and long Korean names, opening Files took
1,228 ms on Crust and 1,054 ms on CrossPoint. Moving down a row took
559 ms and 738 ms respectively. Opening Home was 69 ms slower on Crust.
Opening a value popup was 36 ms slower and moving in it was 134 ms slower.

## Transparent sleep with Wi-Fi on

Since 2.1.0-crust.9, the X3 can show a full-screen PNG over Home, an EPUB
page or Settings in **Transparent** sleep mode. This also works with
an SD-card font. In dark mode, illustrations on landscape EPUB pages
keep their original shades under the picture.

When you press Power from the Wi-Fi list on the X3 with
**Transparent** sleep, you can see the list through a full-screen PNG.
In the emulator the 528 × 792 picture matched CrossPoint 2.1.0 pixel
for pixel. Before 2.1.0-crust.9, the same test showed a black screen with the
Crust Reader logo and “SLEEPING”.

On the X3 and X4, **Transparent** converts each selected PNG into a
[copy in panel order](file-formats.md#transparent-png-overlays-on-the-x3-and-x4).
The copy takes 156,852 bytes on the X3 or 144,036 bytes on the X4.
Crust saves it on the SD card at
`/.crosspoint/sleep_<number>.ovl`. The number comes from the path to
the picture. CrossPoint 2.1.0 ignores the copy.
Crust leaves your PNG alone. It replaces the copy when the picture's
length, time or PNG chunk fingerprint changes, or when the panel or
display settings in the file header no longer match. Moving a picture
creates a new copy at the next use. You can delete old copies yourself.

The first sleep with each new picture takes longer. With a 528 × 792 PNG
on Home, the X3 emulator took 4.8 seconds from Power to the last panel command on first
use and 2.0 seconds on the next sleep. On the default X4 emulator panel,
a 480 × 800 PNG over a book page took 4.4 seconds on first use and
1.8 seconds on the next sleep.

If memory is tight, Crust can read the PNG in more passes. If it must
release the page to finish the copy, you see the default sleep screen
once. The copy is ready for the next sleep. A full or read-only card
can prevent a new copy from being saved. In that case Crust shows the
default screen and logs the reason.

On the Korean test page with an SD card font, the picture and the page
now match CrossPoint in the emulator. Crust can still run out of memory
while keeping the page itself, as on a test page with many distinct
characters. This change does not apply to BMP overlays or
**Cover + Transparent**.

Since 2.1.0-crust.9, the X3 keeps a black-and-white copy of the open EPUB page
for Transparent sleep. It needs 52,272 bytes for the pixels, regardless
of how many different characters the page contains.

If Crust cannot keep the page, it shows the default sleep screen.
Previously it could put the sleep picture over a white background.

With **Transparent** sleep, 2.1.0-crust.10 keeps the Library visible
behind the picture, as CrossPoint 2.1.0 does. This works with the built-in menu
font and with a font from the SD card. Crust still shows the default
sleep screen and logs the reason if it runs out of memory, the available
fonts change during the copy, or the copy cannot reproduce the page.

In 2.1.0-crust.10, the first time you use a PNG for **Transparent** sleep
from the Library or **Text Settings**, Crust saves the same `.ovl` copy
described above if it does not already have one.

All eight X3 tests below show the Library behind a 96 × 128 BMP with
NotoSans from the SD card. They previously showed the default sleep screen.

| Theme | Light mode | Dark mode |
|---|---|---|
| Classic | `x3-o0-d0-draw-sd-library-sleep-t0` | `x3-o0-d1-draw-sd-library-sleep-t0` |
| Lyra | `x3-o0-d0-draw-sd-library-sleep` | `x3-o0-d1-draw-sd-library-sleep` |
| Three Covers | `x3-o0-d0-draw-sd-library-sleep-t2` | `x3-o0-d1-draw-sd-library-sleep-t2` |
| RoundedRaff | `x3-o0-d0-draw-sd-library-sleep-t3` | `x3-o0-d1-draw-sd-library-sleep-t3` |

Keeping the Library visible took more memory for a moment. In the
eight X3 emulator tests above, peak heap use since startup rose from
121,144 to 137,292 bytes in Classic, from 120,744 to 138,624 in Lyra
and Three Covers, and from 119,468 to 139,188 in RoundedRaff. We compared
the development builds just before and after the fix. The numbers were
the same in light and dark mode.

In the X3 tests `custom/x3-o0-d0-crash-7` and `custom/x3-o0-d1-crash-7`,
CrossPoint 2.1.0 kept the System Crash page visible behind a 96 × 128
BMP, while Crust through 2.1.0-crust.8 showed the picture on a blank
white page. In 2.1.0-crust.9, Crust shows the default sleep screen and
logs that the page behind the picture is unavailable.

## The esp-hal firmware (in development)

On the X3 and X4, Settings shows a development version with the short Git
commit. Requests that include the reader version use that text too.

On the X3 and X4 the [Wi-Fi client](esp-hal.md#wi-fi-client) uses a different
radio driver and TCP stack. Connecting and scanning can take a different
amount of time. An HTTPS service can see differences in the TLS handshake.
The reader still accepts TLS 1.2 and 1.3. As before, it does not verify the
server certificate. Saved networks and sign-in values stay in their
existing files. The reader keeps its [station address](flash-inventory.md#identity)
when joining a network. A phone sees a different hardware address when
the reader creates a hotspot.

The [new platform](decisions/07-platform.md) has a different idle state.
When no task has work, the processor waits for an interrupt. It skips the
10 MHz clock step. Battery life needs a check in daily use. This does not
change the automatic sleep setting. In [deep sleep](esp-hal.md#sleep-and-wake)
the picture stays on the screen. Use Power to wake the reader.

On the X3, the new firmware reads the battery and the charging current
one at a time. This avoids the overlapping reads described above. As
before, the charging symbol can disappear when the battery is full
even with the cable connected.

On the ESP32-C3 there is no low-voltage protection in this firmware.
The watchdog restarts a stalled reader. After a crash, the reader uses its
own record to show the crash page and save a report on the card. The
details in the report can differ from the Arduino firmware. An existing
ESP-IDF crash dump in flash stays in place.

The X3 and X4 keep the installed bootloader and both update slots. The
esp-hal firmware confirms a new image after startup checks. Arduino usually
confirms it earlier. If the reader restarts before confirmation, the
bootloader returns to the previous working image. After confirmation you
can still install the earlier release from the SD card. Both directions
keep saved settings. See [updates and return](flash-updates.md).

The X4 uses the same keys, battery scale and sleep choices as the release.
We still need to compare the three panels on real readers. In particular,
check gray pictures, page turns, the battery indicator and the first page
after wake. See [Check an X4 by hand](esp-hal.md#check-an-x4-by-hand).

During panel startup the new driver skips an empty chip select after
reset. That operation carries no command or pixels. The
[panel comparison](esp-hal.md#replay-all-970-recordings) checks every
refresh, including repeated pictures.

File Transfer and Calibre use the [new network stack](esp-hal.md#attachments).
The pages, QR codes and [button actions](#back-and-the-power-button-on-the-server-pages)
are unchanged. Connection times and transfer speeds can differ. A browser
can also show different values for signal strength, free memory and uptime.
The reader still [requires a content length](#chunked-request-bodies) for uploads.

A damaged FAT card can have two files with the same long name in one
folder. Both firmwares open the first matching file. In our test with
two valid entries for `state.json`, the Arduino firmware failed to save
once and deleted the second file while undoing that save. The esp-hal
firmware saved the first file and kept the second one unchanged.

### Bluetooth page turners

Pair the remote once more after switching from the Arduino firmware.
The reader keeps the remote name, address and button mappings in settings.
It uses a different Bluetooth address and a separate set of pairing keys.
The old keys stay in flash for a return to the Arduino build.

Open **Bluetooth Page Turner** in Settings. Even if the switch is on,
**Paired Remotes** shows **No paired remotes** on first use. Turn on
Bluetooth if needed, put the remote in pairing mode, choose **Scan for
Remotes** and select it. Its name appears under the switch when connected.
Open a book and press a page key. On later visits the reader reconnects
to the selected remote. A remote that remembers only one reader may need
pairing again when you switch back.

### Preview readers

The [nine preview profiles](esp-hal.md#preview-boards) use the installed
bootloader and settings. They keep the `2.1.0-crust.11` version text for
the installed application checks. Use the board name and file digest to
identify a preview image. S3 models with USB file transfer give the card
and USB pins to the drive until disconnect. The serial console is unavailable during that time.
Sticky and OnePage have serial only.

On Picco the charging screen stays visible while the cable is connected.
Between checks the processor waits for an interrupt. The Arduino image
uses light sleep here. The difference in current has not been measured.

No preview image has run on a reader or in the emulator. The Mac
comparisons check image structure, wiring and modelled bus traffic.
See the [ten checks for each reader](preview-boards.md) for the expected
hardware results. The earlier user reports for X4 Pro and MetalIO
in [Devices](../README.md#devices) concern the Arduino firmware.

## Known gaps

- On the JPEG page we tested, Crust showed the page 911 ms earlier than
  CrossPoint 2.1.0 but had only 64,628 bytes free at the busiest moment
  compared with CrossPoint’s 129,452 bytes because Crust kept a packed
  copy of the page in memory (111,032 bytes).

- The safeguard for [saved OPDS credentials](#running-out-of-memory-in-the-opds-browser)
  does not cover KOReader Sync. In a host test, the first attempt to
  load a saved account ran out of memory. The file stayed intact until
  the next explicit save. Saving before a successful reload cleared the
  user name, password, server address and custom headers.

- The image viewer could not open PNG and JPEG files in 2.1.0-crust.1 and
  2.1.0-crust.2. It showed "Cannot open file" for PNG and JPEG files while
  BMP files opened. This is fixed in 2.1.0-crust.3.
- In 2.1.0-crust.3, selecting a word on a book page with a PNG or GIF picture
  could restart the reader. This happened when the picture had no cached
  pixels or could not be decoded, for example an interlaced GIF. This is fixed
  in 2.1.0-crust.4: the picture or an empty frame shows. By source reading,
  CrossPoint 2.1.0 does not restart there.
- In 2.1.0-crust.2 to 2.1.0-crust.4, opening a book or a picture from Files with
  an SD-card UI font showed “Indexing” or “Loading” on a white page instead of
  over the file list. This is fixed in 2.1.0-crust.5. CrossPoint 2.1.0 does
  not have this defect.
- In 2.1.0-crust.1 to 2.1.0-crust.8, if you used an SD-card UI font
  and had two or three recent books, the “Loading” message could appear
  on an empty page while the covers loaded. In 2.1.0-crust.9, Home stays
  visible behind the message in both light and dark mode. CrossPoint
  2.1.0 does not have this defect.
- In 2.1.0-crust.3, going to sleep could run very low on memory when a gray XTC
  page was open, a plugin posted a message at sleep and a Wi-Fi network was
  saved. Messages could be lost and the sleep screen could be blank white.
  This is fixed in 2.1.0-crust.4, except for one case: the messages show and
  sleep ends on the sleep picture or the logo. The remaining case is an X3 with
  a gray 528x792 XTC page, the transparent sleep screen and an SD-card UI font.
  There the messages show, but sleep ends on the logo and not on the
  transparent picture.
- In 2.1.0-crust.1 to 2.1.0-crust.4, the word selection screen (Create Clipping
  and Look Up) could leave out letters, digits and signs when an SD-card font
  was the reading font. It could happen after the page had been open for a few
  seconds, because the reader then loads the letters of the next page. This is
  fixed in 2.1.0-crust.5. By source reading, CrossPoint 2.1.0 does not have
  this defect.
- In 2.1.0-crust.1 to 2.1.0-crust.4, a screenshot (Power+Down) of a dictionary
  page, a word selection or a footnote selection was not saved on the X3 in the
  counterclockwise landscape orientation. When memory was tight it was not saved
  in either landscape orientation, on the X3 and the X4. This is fixed in
  2.1.0-crust.5. CrossPoint 2.1.0 does not have this defect.
- Up to 2.1.0-crust.4, going to sleep from the server page, the Calibre page or
  the Hotspot page of File Transfer lost the page on the X3. The "Going to sleep"
  message was over an empty page. Since 2.1.0-crust.5 the page stays visible
  behind the message when memory allows it, as in CrossPoint 2.1.0. If there is
  not enough memory to copy the page, the background is white as before. The
  refreshes of a kept Hotspot page changed with this. With Quick Resume there is
  now one refresh at sleep and one fast refresh at wake, as in CrossPoint 2.1.0.
  Before, there were three each time, and the first was a half refresh.
- Up to 2.1.0-crust.4, the Transparent sleep screen on the X3 and X4 showed the
  default sleep screen instead of a PNG picture that covers more than about
  three quarters of the panel height. A BMP picture of the full panel was also
  left out over a book page. No log line gave the reason. Since
  2.1.0-crust.5 the picture shows as in CrossPoint 2.1.0. If memory is still too
  short, or the file is damaged, the log names the picture and the reason.
  On an X3 with a gray 528 × 792 XTC page and an SD-card UI font, a PNG
  of the full panel is left out and the default sleep screen shows. A BMP
  of the full panel shows there. The X3 can also leave out a PNG
  [over a busy page with Wi-Fi on](#transparent-sleep-with-wi-fi-on).
- In the image viewer, “Cannot open file” can mean there was too little
  memory to open it. When you set a sleep cover, a direct copy can miss an
  error while closing the file. Conversion to BMP checks for this error.
  If replacing the cover and restoring the old one both fail, the old
  cover may remain only as a backup. If saving the settings fails, the
  new sleep mode can stay active until you restart.
- Indic pages stored by 2.1.0-crust.5 or older keep their old letter forms until
  **Delete Book Cache**. A SPIFFS file system of another
  firmware in the "spiffs" flash partition is overwritten, as in CrossPoint 2.1.0.
  A book that mixes three or more styles with large shaping tables prepares its
  fonts more often than in CrossPoint 2.1.0. See [Indic text](#indic-text).
- In the emulator, the X4 with its usual SSD1677 panel shows gray pictures with
  light and dark swapped. With the UC8179 panel of the X4, the same firmware shows
  them right, and so does the X3. This is older than 2.1.0-crust.8. An earlier
  check found the cause in the panel model of the emulator. It was not checked on
  a real X4.
- Since 2.1.0-crust.8, releases are compared with the previous release in the
  emulator on the X3 only. The X4 uses the same image; its cases are run on request.
- On screens with more than 512 distinct visible glyphs, the built-in UI
  font can supply the excess. A tall UI font can push the second image hint
  off the screen, as in CrossPoint.
- Timing and panel signals were checked for changed columns on the X3 UC8253.
  The result still needs a visual check on that panel.
- X4 UltraChip panels have only been checked in the emulator and host tests.
  Timing, ghosting, shades of gray and progress bar edges need a hardware check,
  including in inverted mode.
- Sleep, wake, rotation and battery behaviour still need hardware checks
  after the update to the CrossPoint 2.1.0 code. Other boards are previews.
