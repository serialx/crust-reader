# CrossPoint changes after 2.1.0

**58 commits through 31 December 2026.** Of these, 32 need a maintainer
decision, 11 are planned, 5 are not needed and 10 are taken (one through
the SDK and nine in step 69). This is a snapshot for planning after the
Settings pilot. The end of the range is not a release tag.

- By primary purpose, there are 28 fixes, 10 features, 13 refactors,
  4 tooling or CI changes, 3 documents and 0 standalone translations.
  Six commits edit translations as part of another change.
- **41 commits** touch at least one path present at CrossPoint 2.1.0
  and absent at the Crust parent. New upstream files do not count as
  deletions. With the narrower product filter, **39 of 47** commits
  touch such a path. Take non-binary changes to `.c`, `.cpp`, `.h` or
  `.hpp` under `src/` or `lib/`, excluding paths matching
  `builtinFonts|/icons/|I18n|generated|/test/|hyph|\.html$|vendor`.
  That drops #4919, including both deleted HyphenationCommon files.
  #4849 still passes the filter, but its only absent path is now
  `test/scaled_glyph/ScaledGlyphTest.cpp`, removed in Crust `6477d35a0`.
- **Common base**. Both `2.1.0^{commit}` values are
  `67cd59b8ee37008f0d766fd36ee4be4cebf0fb50`.
  Crust merged that revision as the second parent of `57de759d3`
  on 15 December, after the earlier merge `d2d96ee8a` that day.
  It is the only merge base of Crust `f36c87d454db042b03334c69185a284c7e397e63`
  and CrossPoint `c6539a7ca872b96cd467e8e542360cd30554c408`.
  Thus none of the 58 later commits is in the Crust parent's ancestry.
  The Picco driver change in #4857 reached Crust by a different SDK pin.

## Where the changes meet

Numbers below are pull requests. Use the [commit list](#commit-list)
to look up the diff, source locations and tests.

- **Settings pilot**. Eleven commits edit `src/activities/settings/`.
  Keep the shared list, popup and table work (#4916, #4928, #4935)
  together with per-board filtering (#4852). Exercise font management
  (#4915), light gestures (#4846), indentation (#4940), guidelines
  (#4706), tap zones (#4820), launcher selection (#4559) and shortcut
  keys (#4277). Check short and double power clicks (#4736) on boards
  with separate and shared Confirm keys. Also check the clock picker
  (#4994), the web Wi-Fi list (#4922), shared hints (#4956), BLE
  pairing (#4995) and the Refresh Frequency explanation (#4902).
- **Reader**. Fifteen commits edit `src/activities/reader/`.
  Group link selection, fallback lookup and final page placement (#4842,
  #4887, #4924) with shared location logic (#4897) and footnote
  placement after hyphenation (#4999). Pair progress
  and recovery (#4552, #4866). Replay auto-turn and end-menu input
  (#4636, #4860), light and taps (#4846, #4820), lists and popups
  (#4916, #4928), book-end apps (#4559), guidelines (#4706), gray
  rendering (#4518, #4934) and scaling (#4277). Related code outside
  the activity directory includes shaping and layout (#3333, #4849,
  #4919, #4920, #4940, #5035), indexing and cleanup (#4917, #4927),
  covers and images (#4926, #4822, #5020, #5036), page cache writes
  (#5032), suggestions (#4471), status and memory (#4891, #4954).
- **Library**. Check author grouping and surname order (#3856) with
  shared path indexing (#4917) and Library exclusions (#4471).
- **Connectivity**. Reproduce refusal, timeout and prompt transitions
  together (#4752, #4740, #4928). Test file listings, WebDAV and
  upload fallback together (#4922, #4684). Check #4949 before network
  downloads and #4904 when changing plugin event delivery. Check
  that a power click mapped to Back exits the web server (#4736).
  #4961 covers LCP and OTA parsing as well as CSS, OPF and serial taps.
- **Translation files**. Comparing `lib/I18n/translations/*.yaml`
  by language and key gives **13 new English keys, 0 changed values
  for existing keys and 25 removed English keys**. The additions are
  light swipes (#4846, 1), guidelines (#4706, 1), taps and swipes
  (#4820, 5), launcher and book end (#4559, 2), shortcut button
  (#4277, 4). #4927 drops 16 keys and #4820 replaces 9 old ones.
  Across 35 language files, 536 entries disappear (376 and 160 respectively).
  #4852 and #4875 change generation. #4940 reuses `STR_BOOK_S_STYLE`.
- **Other boards**. #4857 covers Picco. #5016 distinguishes Picco and
  OnePage in the command-line instructions. #4518 limits prerendering
  to EEGO A4, X4 Pro and X4 Classic. #4842, #4846, #4852, #4820,
  #4935 and #4736 depend on touch, light or key capabilities.
  #4934 depends on inverted gray support. #4866 adds M5Paper v1.1, LilyGo T5S3 and
  PaperS3. #4277 adds Metalio E-Ink4-Plus (ESP32-S31), followed by
  #4986. #4960 touches the ESP PNG build including the C61 guard.
  Shared flags (#4916, #4959), SDK pins (#4559, #4277) and NimBLE
  (#4995) also need checks outside the combined X3/X4 profile.

## Compatibility details to preserve

Follow [rule 1](../../../AGENTS.md#rules-that-always-apply). Confirm
these values again against the eventual release.

1. **Sections**. The parent uses 80 in `C/section/mod.rs:141–142`.
   #3333 moves to 81 for Arabic widths. #4706 goes straight to 83
   (82 was development only), sets heading bit `0x04` and uses
   `marginRight` for cell edges. #4924 moves to 84 so anchor maps rebuild.
   #4999 moves to 85 to rebuild footnote lists with the same binary layout.
   #5035 moves to 86 to rebuild headings with the book's font weight.
   Upstream `lib/Epub/Epub/Section.cpp:101–118` at the tip gives partial
   version `0xFE - (version - 28)`, hence `0xC4` at 86. Incomplete is 0.
   Use the code for the final byte. The ImHex example updated in #4706
   still expects 83 (`docs/file-formats.md:495` upstream).
   Keep the 32 CSS bits (#4920) and FNV seeds,
   path lengths and hash byte order (#4917) stable.
   #5020 raises `CSS_CACHE_VERSION` from 22 to 23. Image width and
   height store `auto` as unit 5. #5036 rejects it in all other lengths.
   #5035 raises the CSS version from 23 to 24. Numeric weights above
   500 are bold (previously 700 and up). Ignore unknown weights and
   numbers outside 1–1000. Rebuild old CSS caches and their sections.
   #5032 changes write sizes and checks for short writes at page flush.
   The page bytes and section version stay the same.
2. **Settings**. Keep `/.crosspoint/settings.json` (upstream
   `src/CrossPointSettings.h:526`). Add `edgeLightSwipes` (#4846) and
   `readingGuidelinesEnabled` (#4706), both off by default.
   #4940 uses `paragraphIndentSpaces` value 255 for book style,
   menu entry 0. Stored 0–5 remain numeric. #4820 migrates
   `pageTurnGesture`, `previousPageGesture`, legacy `touchReaderControls`
   and `tapForReaderMenu` into `nextPageSwipe`, `prevPageSwipe`,
   `menuSwipeUp` and optional `tapZones`. Store nine row-major values,
   omit the default grid and require a menu cell. IDs 0–8 mean none,
   previous, next, menu, font settings, toggle bookmark, bookmarks,
   full refresh and back (`src/util/TapZones.h:12–47`). #4277 uses
   `shortcutButtonTapAction`, `shortcutButtonDoubleTapAction` and
   `shortcutButtonLongPressAction`. #4994 changes labels only.
   For `shortPwrBtn` and `doublePwrBtn`, #4736 keeps `PWR_CONFIRM = 5`
   and `PWR_FRONTLIGHT = 10` and appends `PWR_BACK = 11`. Crust derives
   the light default from the last action in
   `rust/crates/crust-settings/src/store/codec.rs:178–191`.
3. **Books and files**. #4552 saves spine count, page 0, count 0
   and no offset for a finished book. #4866 protects an existing
   `progress.bin` on failed EPUB or XTC reads. #4897 affects KOReader
   XPath values. #4471 filters `/My Clippings.txt` and `/crash_report.txt`
   without moving them. Check `/.crosspoint/library.idx` (#4917, #4559),
   font deletion and update rules (#4915), BMP `.tmp` publication
   (#4926) and screenshot dimensions (#4986). #4277 names thumbnails
   by scaled size and can append an 8-bit BMP to a cover or leave a
   `.nogray` marker. #4922 changes path checks and JSON replies,
   #4684 changes the upload transport.
   #3856 keeps index format 2 and raises `CLIX_FOLD_VERSION` from 5
   to 6. The author key sums hashes of folded words except initials
   into 8 bytes, padded with zeros in the 12-byte field. A leading
   `0xFF` becomes `0xFE`. Keep arrival history when rebuilding.
4. **Apps and protocols**. #4559 stores an absolute `customHomeApp`
   path. Match `manifest.json` with `home` true and `app.bin`,
   `device.json` handlers with `app` and `mode` of `read` or `launch`,
   and the separate `app-events.jsonl` queue. A `reader.end` handler
   can set `replaces` to `end of book`. Decide on whole-card access,
   network services and the new dependency before implementation.
   #4277 changes both Dessen and SDK pins and adds `screenWidth` and
   `screenHeight` to device status.
5. **Board identity and power**. Keep the board tags `m5paper`,
   `lilygo`, `papers3` and `metalio_eink4_plus` (#4866, #4277).
   The combined image stays `x4` (upstream `src/network/FirmwareBoardTag.cpp`).
   Keep the [Crust update policy](../../crust-differences.md) in mind
   for #4827. PaperS3 writes a flash record in namespace `cprun`,
   key `state`, with asleep 0, running 1 and reading 2 (#4866).
   #4995 sets `MYNEWT_VAL_BLE_STORE_MAX_CSFCS=4` for bond retention.

## Suggested order and effort

This plan and its estimates predate step 69.

After the Settings pilot, decide the visible and persistent changes first.
If all are accepted, budget **about 68 worker units** before integration
and hardware checks. One unit means one separately tested change.
There are 16 S and 18 M open rows at one unit each, plus nine L rows.
Allow two units each for #4518, #4897, #4922, #4706, #4820 and #4924,
four for #4866, eight for #4559 and ten for #4277. The last two are
the largest uncertainties. Excluding those two and their screenshot
follow-up gives 49 units. These are estimates, not measured costs.

1. Establish the Settings table, labels and board filters first. Bring
   over regression tests for existing Rust equivalents. Measure #4959
   in isolation so later size changes can be attributed.
2. Protect progress and fonts, then fix Wi-Fi, web and BLE behavior.
   Separate the saved-page part of #4866 from board support. These
   changes can prevent loss of existing user data.
3. Port text, positions and rendering together in cache-version order.
   Check #4887 before #4897 and #4924. Add input changes and previews
   against the settled layout. Measure memory before prerendering.
4. Add the launcher and board work separately if approved. Reconcile
   the SDK and Dessen pins in order, then check #4986 on #4277.
   Finish with documentation and translation checks against the final UI.

## How to check this snapshot

From the Crust root, set `upstream` to a local bare repository or working
tree. CI has no CrossPoint clone, so the range check is manual.

```sh
upstream=/path/to/crosspoint-upstream.git
python3 scripts/upstream_ledger.py "$upstream" 2.1.0..c6539a7ca
python3 test/test_upstream_ledger.py
```

The [checker](../../../scripts/upstream_ledger.py) prints rows grouped
by state. It checks membership, uniqueness and state names. It does
not judge the mapping. To inspect a row use, for example,
`git -C "$upstream" show 82285c19`. Compare paths with
`git ls-tree -r --name-only f36c87d45`.

I checked the commit diffs, paths and relevant parent sources offline.
I did not run upstream tests, compare binaries, test hardware, inspect
the contents of unavailable upstream submodule revisions, check every
generated glyph or prove behavior equivalent. PR numbers come from
commit subjects. Later upstream changes are outside this snapshot.

## Commit list

Read oldest first in Git history order. Dates use each committer's local
date, so adjacent dates can go backwards. File counts include tests,
docs, generated assets and submodule pointers. Main files are shown by
basename. **†** means a 2.1.0 path is absent in Crust. The Crust column
names the replacement owners or the nearest existing code for a new
feature. Through 27 December, source lines refer to Crust `f42fdfbb4`
except for step 69 repairs and moved build settings (`3f934d3ea`).
The six rows for 29 and 30 December use step 74 (`fb380cb06`).
The 31 December rows and all path comparisons use Crust `f36c87d45`.

Under `rust/crates/`, expand `C/` to `xp-core/src/`, `L/` to
`xp-layout/src/`, `U/` to `xp-ui/src/`, `F/` to `xp-ffi/src/` and
`A/` to `xp-ffi/src/app/`. Other paths start at the repository root.

**Taken** identifies an existing Crust commit with the effect.
**Not needed** gives the reason in the Crust column. **Planned** means
internal work or documentation. **Needs decision** flags a rule 2
change before porting. Size estimates count remaining changed lines
in Crust, S below 50 (including zero), M from 50 to 300, L above 300.
Tests name new cases or changes to existing checks in the upstream diff.

### 15 to 19 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| ebccd997 | 2026-12-15 | fix(ota): allow 2.1.0-dev to upgrade to 2.1.0 (#4827) | fix | 6 · `OtaUpdater.cpp`, `OtaVersion.h`, `platformio.ini` | Offer stable over same-number dev or RC, treat +slim as metadata | needs decision | `C/ota.rs:44` and `platformio.ini:405`. Preserve Crust tags. Same-revision dev is explicitly rejected at `C/ota.rs:86–87`. | M | OtaVersion precedence and metadata |
| 608608f3 | 2026-12-16 | fix(epub): render Arabic AE (U+06D5) connected (#3333) | fix | 3 · `minibidi.c`†, `Section.cpp`† | Join Arabic AE with final Heh, invalidate sections | needs decision | `C/bidi/mod.rs:138`, `C/section/mod.rs:141` | S | MiniBidiArabic AE isolated, joined and ZWNJ |
| 19468929 | 2026-12-16 | fix: keep device awake while auto page turn is running (#4636) | fix | 1 · `EpubReaderActivity.h`† | Stay awake during automatic turns | taken | Crust 2d9441f15 keeps the reader awake during automatic turns. A stalled partial section still allows sleep. See `A/epub/ownership.rs:124–131`. | S | none |
| e0f8fa18 | 2026-12-16 | fix: retry a refused WiFi scan before showing an empty network list (#4752) | fix | 4 · `WifiSelectionActivity.cpp`†, `WifiSelectionActivity.h`† | Retry an early scan refusal up to three times, 500 ms apart | taken | Crust 72e0f90e2 retries an early scan refusal. See `U/network/wifi.rs:756–795`. | M | test_wifi_scan_retry.py refusal, exhaustion and stall |
| 57c17e41 | 2026-12-17 | fix: show 100% only at a book's end (#4552) | fix | 6 · `EpubReaderActivity.cpp`†, `BookMetadataCache.cpp`†, `BookProgress.cpp`† | Cap at 99% until the last page, save a finished position | needs decision | `A/epub/persistence.rs:20`, `A/epub/book_owner/home_progress.rs:71`, `U/reader/mod.rs:93` | M | BookMetadataCache spine count |
| 665c2ec2 | 2026-12-17 | fix: give the first Wi-Fi auto-connect the full timeout (#4740) | fix | 1 · `WifiSelectionActivity.cpp`† | Allow 15 s for the first saved network, 7 s for later ones | taken | Crust 1fb5e83e4 gives the first saved network 15 seconds on each visit. See `U/network/wifi.rs:193–232`. | S | none |
| 36156d4a | 2026-12-17 | fix: make reader menu -> Links and Footnotes work on touch devices (#4842) | fix | 3 · `EpubReaderFootnoteSelectActivity.cpp`†, `EpubReaderUtils.h` | Highlight links for tapping, switch to a cursor on key input | needs decision | `A/epub/children/footnote.rs:95`, `A/epub/links.rs:5` | M | none |
| b22ca4a2 | 2026-12-17 | fix: sharpen anti-aliased edges of drop caps (#4849) | fix | 3 · `GfxRenderer.cpp`, `ScaledGlyph.h`, `ScaledGlyphTest.cpp`† | Increase edge contrast on enlarged drop caps | needs decision | `C/glyph/mod.rs:791` via `F/textm.rs:891` | S | ScaledGlyph enlarged ramp, unity and clamps |
| 10746539 | 2026-12-17 | chore: Bump freeink-sdk to main for AW32001 Picco charging (#4857) | fix | 1 · `freeink-sdk` | Read charging status on Picco with AW32001 | taken | Crust 43f005581 pins SDK d7bf4563 with 74a36ef. See `freeink-sdk/libs/hardware/BatteryMonitor/src/BatteryMonitor.cpp:162`. Separate SDK history. | S | none in CrossPoint |
| 7afd5445 | 2026-12-18 | feat: Hide "My Clippings.txt" and "crash_report.txt" from Library, Cover Grid, and "Next Book" suggestions (#4471) | feature | 17 · `LibraryBuilder.cpp`†, `HomeActivity.cpp`†, `LibraryListActivity.cpp`†, `NextBookFinder.cpp`† | Hide the two root reports from Library, grid and suggestions, keep browser access | needs decision | `F/library/builder.rs:373`, `F/library/next.rs:64`, `A/home_books.rs:23`, `A/library_list.rs:40` | M | FsHelpers case, LibraryBuilder and NextBookFinder exclusions, test_library_recents.py |
| 5532bb74 | 2026-12-19 | fix: block power shortcuts behind end-of-book menu (#4860) | fix | 1 · `EpubReaderActivity.cpp`† | Block power-key clipping and footnotes under the end menu | taken | Crust ea229e198 keeps the end menu in control. See `A/epub/loop_owner.rs:365–380`. | S | none |

### 19 to 21 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 54548008 | 2026-12-19 | feat: edge swipes for frontlight brightness and warmth (#4846) | feature | 26 · `EdgeLightSlide.cpp`, `MappedInputManager.cpp`, `SettingsList.cpp`†, `SettingsPage.html` | Slide along reader edges for brightness or warmth, save on release or cancel | needs decision | `A/driver.rs:123`, `A/frontlight.rs:87`, `U/settings/table.rs:367` and `src/network/html/SettingsPage.html` | M | EdgeLightSlide levels, limits, cancellation and saving |
| 53d6f895 | 2026-12-20 | perf: remove unused code and strings per board (#4852) | refactor | 17 · `gen_i18n.py`, `SettingsList.cpp`†, `HomeButtonSettingsActivity.cpp`†, `HalGPIO.h` | nothing | planned | `scripts/gen_i18n.py:953`, `U/settings/table.rs:22`, `U/settings/menu.rs`. Include Rust references in board filtering. | M | test_i18n_build_conditions.py macros and touch builds |
| 5b97986a | 2026-12-20 | chore: Remove unused CHARACTER_SETS data (#4875) | tooling or CI | 1 · `gen_i18n.py` | nothing | planned | `scripts/gen_i18n.py:618`. Check `F/i18n.rs:20` and `C/i18n.rs:88` before removing generated data. | S | none |
| ff7c7565 | 2026-12-20 | fix: resolve footnotes correctly (#4887) | fix | 8 · `Section.cpp`†, `AnchorTextOffset.cpp`, `ChapterHtmlSlimParser.cpp`†, `EpubReaderActivity.cpp`† | Find unindexed inline IDs by visible text offset | needs decision | `F/section_cache.rs:229`, `A/epub/book_render.rs:924`, `L/chapter/assembly/mod.rs:188` | M | ChapterHtmlSlimParser span targets and byte order mark |
| 1ecda606 | 2026-12-21 | perf: prerender the next page during the page turn refresh (#4518) | feature | 9 · `EpubReaderActivity.cpp`†, `HalDisplay.cpp`, `GfxRenderer.cpp` | Prepare adjacent text in PSRAM during gray refresh for faster turns | needs decision | `U/reader/render.rs:366`, `A/epub/render/pages.rs:38`, `lib/hal/HalDisplay.cpp` | L | test_page_prerender_invalidation.py and clipping highlights on adjacent pages |
| b9de0a5d | 2026-12-21 | feat(fonts): add Enclosed CJK Letters and Months to the cjk preset (#4906) | tooling or CI | 2 · `fontconvert_sdcard.py`, `sd-card-fonts.md` | Include U+3200–32FF in newly converted cjk fonts | taken | Crust 24855a025 extends the cjk preset. See `lib/EpdFont/scripts/fontconvert_sdcard.py:64` and `docs/sd-card-fonts.md:311`. | S | none |
| c3c1fa82 | 2026-12-21 | docs: explain Never in Refresh Frequency (#4902) | documents | 1 · `USER_GUIDE.md` | Explain Never for periodic full refreshes | planned | `USER_GUIDE.md`, option at `U/settings/table.rs:379` | S | none |
| 68414b15 | 2026-12-21 | fix: reader status bar title overlap (#4891) | fix | 1 · `BaseTheme.cpp` | Fit the title between clock and status items, truncate if necessary | needs decision | `U/reader/status.rs:131` and `U/reader/status.rs:151`, `A/epub/status_paint.rs:146` | M | none |
| ba853763 | 2026-12-21 | docs: say when plugin event subscriptions refresh (#4904) | documents | 1 · `plugin-events.md` | List when subscriptions refresh without a manual restart | planned | `docs/plugin-events.md`, check `F/plugin/scan.rs:23` and its callers | S | none |
| 36db3175 | 2026-12-21 | fix: prevent overriding TTFs in fonts manager (#4915) | fix | 5 · `FontDownloadActivity.cpp`†, `FontInstaller.cpp` | Avoid replacing vector families or deleting loose font files | taken | Crust 1ff65d223 skips vector families during updates and leaves loose files alone. Retry reloads the list after a failed deletion. See `A/updates/fonts.rs:131–158,266–270,286–320` and `A/updates/content.rs:175–180`. | M | none |

### 22 to 23 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| d2c48eaf | 2026-12-22 | refactor: share FNV-1a and path index code (#4917) | refactor | 28 · `Fnv1a.h`, `PathIndexEntry.h`, `BookMetadataCache.cpp`†, `ZipFile.cpp`†, `LibraryBuilder.cpp`†, `PluginEvents.cpp`† | nothing | planned | `C/lib.rs:32`, `C/font/registry.rs:59`, `C/epub/cache.rs`, `C/book_io/zip_index.rs:90`, `F/library/builder.rs`, `F/plugin/scan.rs` | M | Fnv1a vectors and path order, TOC with and without index, ZIP batch lookup |
| d3607129 | 2026-12-22 | refactor: drop duplicate hyphenation accents (#4919) | refactor | 4 · `HyphenationCommon.cpp`†, `Hyphenator.h` | nothing | planned | `L/hyphen/mod.rs:69` still composes marks. Check normalized input before pruning. | S | EmDashLineBreaking decomposed accents |
| 2884f845 | 2026-12-22 | refactor: keep one list of CSS property flags (#4920) | refactor | 3 · `CssParser.cpp`†, `CssStyle.h` | nothing | not needed | `C/css/style.rs:82` and `C/css/style.rs:188` already use one 32-field table and merge by bit. | S | CssParser flag positions and cascade |
| 9424a2d6 | 2026-12-22 | refactor: centerlize list screens rules (#4916) | refactor | 38 · `UiListActivity.h`†, `UiAppHost.cpp`, `SettingsListActivity.cpp`†, `EpubReaderMenuActivity.cpp`† | nothing | planned | `U/list.rs:108`, `A/settings/section.rs:68`, `A/epub/children/menu_view.rs:120`. Check component-style flag separately. | M | text settings layout harness adjusted |
| 5e3e470f | 2026-12-22 | refactor: deduplicate menu screens components (#4928) | refactor | 18 · `SettingsList.cpp`†, `SettingLabels.h`, `WifiSelectionActivity.cpp`†, `OptionPopup.h`, `TextSettingsActivity.cpp`† | Use popups for Wi-Fi save and forget, share option labels | needs decision | `U/network/wifi.rs:242`, `A/popup.rs`, `U/settings/table.rs:351`, `U/text_settings/labels.rs:81` | M | test_wifi_prompts.py answers, Back and release handling |
| 59f98126 | 2026-12-22 | refactor: dead code cleanup (yet again) (#4927) | refactor | 73 · `FontDecompressor.cpp`†, `ParsedText.cpp`†, `ZipFile.cpp`†, `TxtToHtml.cpp`, `english.yaml` | nothing | planned | `C/font/stream.rs:32`, `C/sdfont/load.rs`, `L/para/paragraph_layout.rs`, `C/book_io/zip_index.rs`, `lib/I18n/translations/english.yaml`. Check remaining Rust uses. | M | SD font, builtin header, TXT and ZIP harness changes including Markdown tag |
| 0096f2ad | 2026-12-22 | refactor: share one BMP header writer (#4926) | refactor | 22 · `BmpStreamWriter.cpp`†, `BitmapHelpers.cpp`, `CoverToBmpConverter.cpp`, `HomeActivity.cpp`†, `BmpViewerActivity.cpp`†, `ScreenshotUtil.cpp` | Publish finished covers through a temporary file, share BMP headers | needs decision | `C/gif/decoder/bmp.rs:7`, `C/book/cover.rs:154`, `A/home_thumbnail.rs`, `A/viewer/cover.rs`, `A/screenshot.rs:144` | M | BmpStreamWriter reference bytes, CoverImage publish, size, copy and failures |
| 5b068e44 | 2026-12-22 | chore(cleanup): centralize location finding logic (#4897) | refactor | 15 · `ChapterXPathResolver.cpp`†, `ProgressMapper.cpp`†, `ChapterHtmlSlimParser.cpp`†, `VisibleTextUtils.h` | Align sync and layout positions for entities, hidden text and nested elements | needs decision | `C/sync/xpath.rs:295`, `C/sync/reverse.rs:122`, `C/sync/mapping.rs:189`, `L/chapter/text.rs` | L | KOReaderXPathResolver and locator round trips, wrappers and missing targets |
| d1039deb | 2026-12-22 | fix(jpeg): Prevent out-of-bounds reads during bilinear upscaling (#4822) | fix | 3 · `JpegToFramebufferConverter.cpp` | Clamp both axes at decoded block edges when enlarging JPEGs | not needed | `C/image/mod.rs:722–744` and `C/image/mod.rs:844–864` already clamp both neighbors in the frame and cache paths. | S | ImageScaling wide JPEG block start and cache |
| 8be00a4d | 2026-12-22 | refactor: web files handlers (#4922) | refactor | 20 · `CrossPointWebServer.cpp`†, `WebDAVHandler.cpp`†, `ProtectedPaths.h`, `ChunkedReply.h`, `SettingsPage.html` | Normalize file paths, escape reply controls, show Retry on Wi-Fi list failure | needs decision | Crust d4beebb82 takes only the system folder name checks. See `F/system_items.rs:2–3`, `F/web_jobs/paths.rs:15–22` and `F/web.rs:728–731`. The remaining path and reply changes and the Settings retry still need a decision. | L | ChunkedReply escapes, FsHelpers normalization, ProtectedPaths segments |
| 48e75bb2 | 2026-12-23 | refactor: replace the settings builder function with a constant table (#4935) | refactor | 6 · `SettingsList.cpp`†, `SettingsList.h`†, `SettingsActivity.cpp` | nothing | not needed | `U/settings/table.rs:367` already has static rows with board selection at `U/settings/table.rs:208–214`. | S | none |

### 23 to 25 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 8502ed41 | 2026-12-23 | fix: keep EPUB images visible in Night Mode (#4934) | fix | 1 · `EpubReaderActivity.cpp`† | Dither images in Night Mode when gray refresh is unavailable | needs decision | `U/reader/render.rs:366` and `U/reader/render.rs:463`, `F/page_render/images.rs` | M | none |
| c23953ee | 2026-12-23 | fix: fall back to HTTP upload when the browser refuses the WebSocket (#4684) | fix | 1 · `FilesPage.html` | Fall back to HTTP on WebSocket construction failure, respect cancel | taken | Crust 6c3877444 retries uploads over HTTP and respects cancellation. See `src/network/html/FilesPage.html:3358–3367,3774–3800`. | S | none |
| 5803f427 | 2026-12-24 | feat: add "Book's style" option to Paragraph Indention setting (#4940) | feature | 10 · `ParsedText.cpp`†, `ParagraphIndentMigration.h`, `SettingsList.cpp`†, `CrossPointSettings.cpp`, `TextSettingsActivity.cpp`† | Offer book CSS indentation alongside 0–5 spaces | needs decision | `U/settings/table.rs:412`, `F/settings/table.rs:155`, `L/para/paragraph_layout.rs:214`, `U/text_settings/labels.rs` | M | ParagraphIndentation migration and CSS, ClippingHighlight signature |
| 1967e86b | 2026-12-24 | fix: hold the render lock while releasing font caches before a download (#4949) | fix | 1 · `CatalogActivity.cpp`† | nothing | not needed | `A/catalog/shell/transfer.rs:50` calls `A/catalog/shell.rs:605–615` which already takes the render lock around release. | S | none |
| 82285c19 | 2026-12-24 | feat: add optional reading guidelines (#4706) | feature | 28 · `Section.cpp`†, `TextBlock.cpp`, `ChapterHtmlSlimParser.cpp`†, `SettingsList.cpp`†, `TextSettingsActivity.cpp`†, `EpubReaderActivity.cpp`† | Draw optional lines below body text, skip headings and respect table edges | needs decision | `C/section/mod.rs:141`, `L/chapter/assembly/mod.rs`, `C/page/render.rs`, `U/settings/table.rs`, `U/text_settings/labels.rs:50`, `A/epub/render.rs` | L | Guideline baselines, ruby, headings, drop caps, cells and flag round trip. Clipping and layout harnesses updated. |
| f4462c74 | 2026-12-24 | feat: configurable tap zones (#4820) | feature | 46 · `TapZones.h`, `TapZonesSettingsActivity.cpp`, `SettingsList.cpp`†, `CrossPointSettings.cpp`, `ReaderActivity.cpp`†, `EpubReaderActivity.cpp`† | Edit a 3×3 reader tap grid, mirror for RTL and migrate gestures | needs decision | `U/settings/table.rs:439`, `F/settings/table.rs`, `A/settings/section.rs`, `U/reader/input.rs:170`, `A/epub/base.rs:347` | L | TapZones actions, grid validity, RTL, migration, touch-off menu and side-button harness |
| 5902dbca | 2026-12-24 | fix: stop heap fragmentation after opening books (#4954) | fix | 6 · `Epub.cpp`, `BookFontSystem.cpp`, `ClippingStore.cpp`, `HalClock.cpp`, `BaseTheme.cpp` | Free indexing and font buffers earlier, prewarm time locks and round half percentages up | needs decision | `A/epub/book_owner/package.rs:32`, `A/clippings/record.rs`, `U/reader/status.rs:66–100`, `lib/hal/HalClock.cpp`. I am not sure which retained allocations still matter without heap traces. | M | none |
| a7821a29 | 2026-12-25 | feat: Adds dessen runtime for custom home launchers  (#4559) | feature | 34 · `dessen`, `DessenAppActivity.cpp`, `CrosspointServices.cpp`, `HomeApps.cpp`, `PluginEvents.cpp`†, `EpubReaderActivity.cpp`†, `SettingsActivity.cpp` | Run plugin apps as Home or at book end, queue local events and allow service calls | needs decision | `F/plugin/scan.rs:23`, `F/plugin/outbox.rs`, `A/catalog/plugins.rs`, `A/epub/events.rs:81`, `A/settings/section.rs`. I am not sure where to host the new VM. No Dessen module yet. | L | LibraryIndexFile unsorted and malformed folders, test_dessen_network_guard.py and test_dessen_overlay_memory.py |
| bc9d22c6 | 2026-12-25 | fix: widen the Lyra button hints so fewer labels wrap (#4956) | fix | 1 · `LyraTheme.cpp` | Widen bottom hints from 80 to 92 pixels and move them | needs decision | `src/components/themes/lyra/LyraTheme.cpp:53–59` | S | none |

### 25 to 27 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 56663886 | 2026-12-25 | feat: adds official builds for older beta devices (#4866) | feature | 19 · `platformio.ini`, `HalPowerManager.cpp`, `main.cpp`, `FirmwareBoardTag.cpp`, `EpubReaderActivity.cpp`†, `XtcReaderActivity.cpp`†, `release.yml` | Ship three more boards, handle power cuts and keep unread saved positions | needs decision | Crust cea96340d keeps an unreadable saved position. See `A/epub/lifetime.rs:231–236`, `A/epub/navigation.rs:377–387`, `A/epub/xtc/page.rs:146–156` and `U/xtc.rs:12–17`. Board builds and power-cut handling still need a decision. | L | test_epub_saved_page.py and test_xtc_saved_page.py unread, damaged and replaced positions |
| 8a55ff86 | 2026-12-26 | feat: Add UI scaling & Metalio 4 Plus support (#4277) | feature | 149 · `platformio.ini`, `HalDisplay.cpp`, `GfxRendererGray16.cpp`, `ReaderFontSizes.cpp`†, `SleepActivity.cpp`†, `EpubReaderActivity.cpp`†, `SettingsList.cpp`†, `CrossPointWebServer.cpp`† | Scale UI and touch, support Metalio Plus with 16 gray levels, shortcuts and larger covers | needs decision | `lib/hal/HalDisplay.cpp`, `lib/GfxRenderer/GfxRenderer.cpp`, `F/hal/display.rs`, `A/sleep.rs`, `A/epub/settings.rs:259`, `A/epub/render.rs`, `U/settings/table.rs`, `F/web/status.rs`. I am not sure about the S31 backend. New chip and SDK required. | L | S31 radio and chapter gate, Gray8 BMP, guideline edge, icon keys, light drag, remote, side buttons and text settings |
| 2ef913b9 | 2026-12-27 | fix(epub): following footnotes back and forth sometimes go to the wrong page (#4924) | fix | 7 · `Section.cpp`†, `ChapterHtmlSlimParser.cpp`† | Resolve anchors after line carry and page breaks, wait for emitted pages | needs decision | `L/chapter/assembly/mod.rs:188`, `F/section_cache.rs:229`, `C/section/mod.rs:141` | L | ChapterHtmlSlimParser page boundaries, tables, empty blocks and drop caps, test_find_anchor_during_build.py |
| a61c79d9 | 2026-12-26 | fix(metalio-plus): screenshot the full screen (#4986) | fix | 1 · `ScreenshotUtil.cpp` | Capture all physical pixels on a scaled panel | needs decision | `A/screenshot.rs:144`, `src/util/ScreenshotUtil.cpp` after #4277 | S | none |
| dac31902 | 2026-12-27 | perf: take PNGdec's CRC-32 from ESP ROM (#4960) | tooling or CI | 2 · `patch_pngdec.py`, `platformio.ini` | nothing | not needed | `C/png/mod.rs:4` and `C/png/mod.rs:582` use Rust inflate. No PNGdec library in `platformio.ini`. The remaining patch hook at `platformio.ini:910` is for SIMD. | S | none |
| 4298ea7f | 2026-12-27 | chore(build): disable GCC interprocedural SRA (#4959) | tooling or CI | 1 · `platformio.ini` | nothing | planned | `platformio.ini` shared build flags. Measure `-fno-ipa-sra` with the remaining C++ code. | S | none |
| 8e1067ac | 2026-12-27 | fix(clock): move Vancouver to fixed UTC-7 timezone (#4994) | fix | 1 · `Timezones.cpp`† | List Vancouver with fixed UTC−7 Phoenix instead of Los Angeles | taken | Crust cb92eedb2 changes the labels and 69d43c255 updates the test. Saved indices and rules stay the same. See `rust/crates/crust-settings/src/clock/zones.rs:35–37`. | S | none |
| 82bb8a3c | 2026-12-27 | fix(ble): pairing a second remote deletes the keys of the first (#4995) | fix | 1 · `platformio.ini` | Keep the first remote bonded when pairing another | taken | Crust 390b2d5dd provides one client feature slot per bond. See `platformio.ini:284,298–300`. Remotes that already lost their keys need pairing again. | S | none |

### 29 to 30 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 61368c1a | 2026-12-29 | fix(epub): list a footnote on the page of its reference after hyphenated words (#4999) | fix | 11 · `Section.cpp`†, `ParsedText.cpp`†, `ChapterHtmlSlimParser.cpp`†, `FootnoteEntry.h` | Place each footnote where its link starts, even after hyphenation or line carry | needs decision | `L/chapter/assembly/mod.rs:652–664` counts words. `C/section/mod.rs:141` still uses 80. | M | ChapterHtmlSlimParser soft hyphens, repeated links, carried lines and breaks inside links |
| 2b8d4151 | 2026-12-29 | docs: update cli installation instructions (#5016) | documents | 1 · `README.md` | Show esptool 5 commands by board and warn that Picco uses `0xE0000` | planned | `README.md:263–271` covers SD updates and PlatformIO uploads. Check the Picco warning against Crust's instructions. | S | none |
| d2248dd7 | 2026-12-29 | perf: parse without sscanf and strtof (#4961) | refactor | 7 · `AsciiText.h`, `CssParser.cpp`†, `ContentOpfParser.cpp`†, `main.cpp`, `LcpDevice.cpp`†, `OtaVersion.h` | nothing | planned | CSS and OPF share `C/text.rs:4–16`. Check trailing space in `C/epub/opf.rs:223–231`, hex pairs in `F/web_jobs/lcp.rs:156–185` and version limits in `C/ota.rs:7–14`. | S | ContentOpfParser include path only |
| a4db019d | 2026-12-29 | fix: library author shelf merges or splits authors (#3780) (#3856) | fix | 7 · `LibraryBuilder.cpp`†, `LibraryFormat.h`, `LibraryText.cpp` | Distinguish authors with shared prefixes and keep each author's books together on surname ties | needs decision | `C/library/format.rs:31`, `C/library/text.rs:264–270`, `F/library/builder.rs:821–824` | M | LibraryBuilder stale indexes, backups and surname ties, LibraryText long names and shared words |
| 0af5896d | 2026-12-30 | fix: honor auto for image width and height (#5020) | fix | 5 · `CssParser.cpp`†, `CssParser.h`, `CssStyle.h` | Let `auto` override a less specific image width or height | needs decision | `C/css/style.rs:475–483`, `C/css/limits.rs:4` | M | CssParser cascade, inline overrides and cache round trip |
| 82ff6e63 | 2026-12-30 | feat: add Confirm and Back power button actions (#4736) | feature | 8 · `CrossPointSettings.h`, `SettingsList.h`†, `MappedInputManager.cpp`, `CrossPointWebServerActivity.cpp`† | Offer Confirm and Back on a separate power key, keep long presses for sleep and handle Back during web transfers | needs decision | `rust/crates/crust-settings/src/store/schema.rs:346–367`, `U/app/power.rs:105–120`, `A/transfer.rs:395–401` | M | test_remote_button_input.py single Confirm, single and double Back, hold to sleep |

### 31 December

| Commit | Date | Subject and PR | Kind | Files | Effect | State | Crust at the parent | Size | Upstream tests |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| a40ba056 | 2026-12-31 | fix: accept cached auto only for image sizes (#5036) | fix | 2 · `CssParser.cpp`† | Accept cached `auto` only for image height and width | needs decision | Applies only with #5020 (`0af5896d`), whose decoder allowed unit 5 in every length. Crust rejects it in all 12 fields at `C/css/style.rs:216–224` and `C/css/mod.rs:491–495`. | S | CssParser unit 5 in each cached length |
| 52389085 | 2026-12-31 | fix(epub): respect CSS font-weight in headings (#5035) | fix | 8 · `Section.cpp`†, `CssParser.cpp`†, `CssParser.h`, `ChapterHtmlSlimParser.cpp`†, `file-formats.md` | Use bold as the heading default and honor CSS overrides. Rebuild sections at 86 and CSS at 24. | needs decision | `L/chapter/start.rs:478–499` forces bold. `C/css/style.rs:378–391` uses 700 as the threshold. `C/section/mod.rs:141` and `C/css/limits.rs:4` still use 80 and 22. | M | ChapterHtmlSlimParser heading defaults and overrides, CssParser numeric weights and invalid declarations |
| c6539a7c | 2026-12-31 | perf: buffer page cache writes (#5032) | refactor | 10 · `Page.cpp`, `Page.h`, `ImageBlock.cpp`, `ImageBlock.h`, `TextBlock.cpp`, `TextBlock.h` | Batch writes in a 2,048-byte buffer, flush per page and keep file bytes unchanged | needs decision | `L/chapter/assembly/storage.rs:46–130` already buffers a whole page of variable size. `section_cache::append` writes it in one call at `F/section_cache.rs:488–501`. Measure SD write counts and sizes, section build time and peak heap first. | M | PageSerialization consecutive large page offsets, short writes and truncated pages |
