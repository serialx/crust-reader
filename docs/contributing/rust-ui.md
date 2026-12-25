# Rust UI coexistence

The Rust application in `xp-ffi/src/app` owns the main-loop policy, current activity,
retained parents, pending transition, Home gestures and screen, and EPUB session. `ActivityManager`
forwards native callers through `xp_app.h`; it retains the physical render task,
RenderLock and completion notification. There is one activity stack, owned by
`xp-ui::app::Application`. Its entries are the Rust screen owners in
`rust/crates/xp-ffi/src/app/mod.rs:250-288`: Home, Files, Library, Settings and
section visits, the keyboard, Wi-Fi and network mode selection, the frontlight
panel, KOReader settings and manual sync, updates, the catalog shell and USB,
EPUB and XTC sessions, reader children, Definition, sleep, startup and dialogs.
The fixture-only `Legacy` owner is compiled only under `app-test` and `test`
(`rust/crates/xp-ffi/src/app/mod.rs:278-284`).

`xp_app_init`, `xp_app_loop`, `xp_app_render` and `xp_app_event` are the application
boundary. The shipping `XpAppPlatform` has three tables: `resources`, `runtime` and
`epub` (`rust/crates/xp-ffi/include/xp_app.h:503-510`); `xp_app_init` rejects a null
table (`rust/crates/xp-ffi/src/app/mod.rs:1717-1723`). `xp_epub_session.h` supplies
the physical leaves for the EPUB session. The `legacy` fixture table is compiled
only under `XP_APP_TEST` (`rust/crates/xp-ffi/include/xp_app.h:258-274`). Native code supplies resource and
presentation leaves; screen state and navigation stay in Rust. General button
remapping stays in `MappedInputManager`; Rust owns Home timing, deferred actions,
global navigation and loop dispatch.

The scene interface is `rust/crates/xp-ffi/include/xp_ui.h:8` (ABI version 2).
The [full-screen message](../../rust/crates/xp-ffi/src/app/dialog.rs) copies the text on launch and paints synchronously on entry.
The [XTC chapter picker](../../rust/crates/xp-ffi/src/app/epub/xtc/chapters.rs) owns a stateful list.
The [catalog shell](../../rust/crates/xp-ffi/src/app/catalog/shell.rs) handles OPDS, plugins and Hub.
Settings sections use the Rust section visit
(`rust/crates/xp-ffi/src/app/settings/section.rs`); update screens use the Rust
update session with the native `UpdateCanvas`
(`rust/crates/xp-ffi/src/app/updates/mod.rs:74-110`,
`src/activities/settings/UpdateCanvas.h`). Network mode selection and Wi-Fi
selection are Rust owners described below; OPDS, plugins and Hub use the Rust
catalog shell (`rust/crates/xp-ffi/src/app/catalog/shell.rs:1-6`).
Home calls its Rust model and view directly and has no native activity class.

The [Library session](../../rust/crates/xp-ffi/src/app/library_list/session.rs)
owns the open index, pins, search and group maps. Only entry prunes Recent
and checks dirty and metadata flags. The shared row presenter publishes the
painted tab's scroll feedback and header controls. The render token protects
the visible window of up to 24 rows. On exit, navigation takes the query and
painted state. To replay, it reopens the index and builds a private window.
The renderer checks the rebuilt rows against the saved receipt.

Network mode selection is a Rust `StableOwner` in `app/network_modes`.
`xp-ui::network::modes_owner` owns its list, input, scene publication and result
decision. Rust measures and paints the visible rows using translation keys
and static icon masks from `NetworkModeSelectionActivity`. Its four callbacks
in `xp_network_owner.h` supply layout, rows and diagnostics. Rust maps the
selected translation key to the child or action. The native row source still
describes the saved rows for sleep replay.
The shared `xp_ui_settings_list_*`, `xp_ui_settings_hit` and
`xp_ui_settings_view` exports (`rust/crates/xp-ffi/include/xp_ui_settings.h:141-150`)
have no shipping native caller; only host fixtures such as
`test/ui_settings/SettingsTarget.cpp:54-59` call them.

`xp-ui::settings::actions` decides how a Settings menu handles activation,
confirmation and child return. The native list lends the current field or
dictionary label only for the edit. `xp-ffi/src/settings/actions.rs` uses the
same library builder as Home and the same clock operations as Wi-Fi selection.
The list holds the render lock during a rebuild and waits for the syncing
frame before starting a manual clock sync. Only a successful sync marks and
saves the clock. The band preview records sample progress and text before
the native host samples the battery and clock for the first band.

Wi-Fi selection is a Rust `StableOwner` in `app/wifi`.
`xp-ui::network::wifi_owner` owns its model, rows, input, scene and effect sequencing.
Settings, loan recovery and reader sync create the owner directly. It owns
a private native mutex and uses the app font registry to measure text.
The physical table supplies screen, theme and language facts. Settings
disables auto-connect and keeps the displayed view for the restart popup
after either result. Loan recovery needs the view on connection and sync
needs it on cancellation. The popup rebuilds the saved rows and labels
without starting the radio.
Rust sequences sync entry and the plugin-only outbox pass. `ManualSync` in
`rust/crates/xp-ffi/src/app/epub/manual_sync.rs` owns the visit, result handling,
run guards and exit restart
(`rust/crates/xp-ffi/src/app/epub/manual_sync.rs:285-306,331-362`); `ReaderSync.cpp`
lends the native service adapters. Rust paints
selector labels through the App text painter. Buffered headers reserve space for the count in Rust.
Band headers keep the shared sampled header. The selector draws the MAC line
and uses the Rust button hints on both paths.

Saved credentials live in `xp-ffi/src/settings/wifi.rs`. The selector, web
handlers and sleep join use the same Rust rows. In `settings/sleep_network.rs`,
Rust snapshots up to two choices and shares one attempt between plugin delivery
and book sync. Each call borrows the radio operations and optional loading popup
from `SleepNetwork::join` in `src/main.cpp`. The entry point can go away when
Rust calls the join directly during sleep entry (R6).

The file lock serializes loads and saves. The separate row lock
protects snapshots and mutations and is released before SD writes. The native
`XP_WIFI_STORAGE` table supplies blocking mutex operations, file buffers and HAL
calls, the eFuse key, mbedTLS base64 and diagnostics.

Wi-Fi Save and Forget dialogs use the SDK's line breaks and alignment rules in
`xp-ffi/src/app/wifi/paint.rs`. Layout finishes before painting, so cold glyph
loads do not keep the fitting scratch on the stack.
The owner lends its two 64-byte header buffers after the headers have painted;
the next frame rebuilds both headers. Only FlowText treats paint labels 1 and 2
as mutable scratch, borrowed synchronously without adding ABI fields. Its callers
emit at most two lines from a 32-byte SSID plus a translated prefix, or a translated
title. Translation and lifetime tests enforce the buffer bound; this loan is not
a general replacement for the SDK's 16-line, 220-byte layout capacity.

The saved Wi-Fi view replays borrowed text through the same Rust painter.
Calibre uses `xp_ui_network_calibre_progress` for the bar and percentage label
in both live and recorded scenes. The web server borrows the encoded QR modules
for `xp_assets_qr_band` on a framebuffer. Its band presenter still records the
modules before transfer.

## Application ownership

Replace and sleep exit and drop the current owner and retained parents under
RenderLock; push retains the parent without exit. On pop, the application takes
the result before exiting and destroying the child under RenderLock. It restores
and publishes the parent as the render target, then unlocks before synchronous
result delivery. Destruction of any Pages transferred to the child precedes
parent delivery.

Rust reader children return an owned `ReaderChildResult` through
`ActivityResult::Child` (`rust/crates/xp-ffi/src/app/mod.rs:175-203`). The EPUB
parent's typed receiver consumes it through its pending child intent; a selected
chapter anchor moves into navigation state (`rust/crates/xp-ffi/src/app/epub/child_result.rs:25-49`).
All shipping children are Rust owners. `ActivityResult::Legacy` and the `Legacy`
target exist only under `app-test` and `test`
(`rust/crates/xp-ffi/src/app/mod.rs:160-161,181-182`). Result
storage stays alive until delivery returns; a handler must copy borrowed text if
it keeps it beyond that call. Handlers enqueue transitions; the outer driver
drains them after the result producer returns, so a callback cannot destroy the
storage it is still reading. Entry also runs after unlocking.

Loop-only navigation and driver state are separate from render-only command/text
storage. Brief model critical sections protect scalar snapshots and publication.
They contain no allocation, storage, logging or blocking calls. RenderLock keeps
activity pointers alive through rendering and destruction. Home entry publishes
readiness only after its identities are complete, so an early render notification
defers rather than borrowing partly initialized data.

Home owns recent identities, cover paths, typed text/resources, prepared wrapped
lines, commands and the cover cache. Commands use a reused fallible vector bounded
at 128 entries. Rust wraps titles into reusable line buffers and clips the last
line, author and menu labels using the same font registry and ellipsis search
as Wi-Fi. Drawing borrows the prepared strings. Numeric resource encoding
exists only at the shared scene boundary. The native `RustAppResources` leaves
supply storage/book/font/display services; they do not own Home selection or
publication. The grid cache retains the capability-aware PSRAM allocation path.
For [Home and grid thumbnails](../../rust/crates/xp-ffi/src/app/home_thumbnail/paint.rs),
the native bitmap reader lends one packed row at a time. Rust centers the
art within a fixed clip, applies the grid shift and either paints the borrowed
target or stages masks in the current plan. A short read refuses the recording.
Home and its sleep replay share the [Rust cover placeholder](../../rust/crates/xp-ffi/src/app/icons/placeholder.rs).
The renderer lends the active target. Rust paints two fills, the border and
the rotated cover mask, or records them in that order for band replay.

Grid titles, dialog text, percent hints, settings rows and reader lists use
[the same Rust line fitter](../../rust/crates/xp-ffi/src/app/text_fit.rs).
For wrapped height it follows the SDK's line breaks and counts up to 16 lines
of at most 220 bytes each. A zero line limit means one line. Dialog metrics
borrow the app font registry only during the layout call. On X3, Library and
the image viewer can rebuild a confirmation after its dialog closes. Replay
lends four labels and the selection to `xp_app_confirmation_view` and uses
the same metrics as the live dialog.

Home's display keys include Continue and distinguish Plugins from OPDS, while the
navigation enum describes destinations. `HomeState::menu_keys` supplies the display
order; `home_text.rs` maps those keys to translations, and `PaintContext` maps them
to native theme icons. These mappings remain separate because translations and
icons are native services; a row change must update all three together.

`STR_CONTINUE_READING`, `STR_BROWSE_FILES`, `STR_NO_OPEN_BOOK`, `STR_START_READING`
and `STR_RESUME` are referenced only under `rust/crates`. The default scan includes
it; when generating with `--strip-unused` and an explicit `--src-dirs`, keep
`rust/crates` alongside `src` and `lib`.
`test/i18n_oracle/test_ids.py` checks the mixed-language scan and matching IDs.

The former Home exports and mirrored C layouts are removed. `xp_ui_home.h` still
supplies layout facts for Files and Library. The
`app-test` feature provides host-only setup, observations and historical oracle
adapters; it must never be enabled for firmware. Some adapters replace named inner
methods to preserve their original fixture boundary. Separate composition tests
exercise the ordinary owner through App without those policy replacements.
Firmware symbol inventories must exclude both `xp_app_test_*` and `xp_epub_test_*`.
The reader oracle documentation describes the scope of each kind of test.

## Loop sampling

The same pass calls the [power, tilt, light and idle HAL policy](rust.md#app-loop-hal-calls) directly.

The native `loop_settings` leaf supplies stored sleep minutes in the existing
32-bit `XpAppSettings.sleep_minutes` slot. The Rust driver calls the same
`xp_setting_sleep_ms` policy directly at the timeout check. The native millisecond
accessor is retired. Input's Home-action sampling still calls `loop_settings`
independently; it needs the current Home binding, not a sleep duration.

Each EPUB session lazily borrows the boot-lifetime native input-source table once.
Only its address is retained. Rust supplies the current Home action to each query
and consumes tilt events directly; button, hold, repeat and gesture queries still
read current input, including consumption by earlier callbacks. The
[input composition contract](rust.md#app-loop-input-calls) describes poll ordering
and the retained native-screen path. Idle admission
reuses its input facts and settings for the confirm threshold, before any input
consumer runs. The ordinary page path reads facts again after touch handling.

Rendering must not query the live input frame: the loop polls before acquiring
the render lock. Opening Contents/Text/More publishes its density choice alongside
the panel mode under the existing model critical section. Render copies that
value under the same critical section; later cursor changes do not change density.
The overlay fixture aborts on any live input-facts query from its render entry.
This does not resolve the separate frontlight state race.

The page-dispatch method keeps a stack-local settings snapshot for `orientation`,
`remove_read_recents`, `move_finished`, `touch_controls`, `long_menu` and
`short_power`. Settings-changing orientation and overlay branches return;
helpers that can write settings keep their fresh reads. There is no cross-loop
settings cache. UI settings and web writes run in their active activity's loop;
reader callbacks run synchronously, and transitions/results drain outside the
page dispatch. Font loading can update font selection separately, so this
snapshot is not used for font resolution or layout.
Reuse depends on writers running on the loop task or not touching these six
fields; a writer on another task would invalidate that assumption.

EPUB, Text Settings, runtime controls, successful clock sync, timezone and
status edits save through `xp-ffi/src/settings/save.rs`. Returning from
language, clock or status settings saves again, even after Back. The language
return also rebuilds the section so cached labels follow the new language.
Text Settings commits a toggle immediately,
a popup value on confirmation and a font after the native host applies it
and releases the render lock. During loading, `xp_sd_fonts_apply` saves each
font correction before resuming the continuation under that lock. A failed
write leaves the edit active. Returning to the reader overlay still has its
own save. The runtime and clock slots apply the native values first.
`XP_SETTINGS_STORAGE` holds the existing store mutex while
Rust streams JSON to the native file buffer.

The list of all settings is one constant table,
`rust/crates/xp-ui/src/settings/table.rs`. A row has the key in
`settings.json`, the name, group, choices or limits, the field and the
conditions for the file, the screens and the web page. The row order is the
order in the file. The values stay in the C++ `CrossPointSettings`, because
much C++ code still reads them. `xp_settings_table.h` lists each field with its
offset and size. `src/SettingsBoard.cpp` checks them against the class, and
`settings/table/record.rs` checks them against the Rust offsets, both when
compiling. `src/SettingsBoard.cpp` also reports what the board has.
KOReader credentials have their own store. Their rows have no field and are
excluded from the file.

A disabled BLE tick still records the scene/visit, consumes connect and paint
requests, cancels pending starts, and attempts radio shutdown. It then clears
the link note and returns without computing enabled-radio verdicts. Every tick
reads the live enable setting; enabled, idle-stopped and reconnect paths retain
the normal state machine.
The reader checks for link-note changes only while a status title has been drawn.
The render lock protects that check. A drawn title with no current note still
polls so a new note can appear; a hidden or not-yet-drawn title cannot request a
note repaint and skips the status fetch.

## Reader child ownership

| Route | State, storage and results | Native services |
| --- | --- | --- |
| Menu, Chapters, Percent and QR | [`epub/children/`](../../rust/crates/xp-ffi/src/app/epub/children/) owns each child; Application retains its EPUB parent and delivers owned results | [`RustReaderDrawing.cpp`](../../src/activities/reader/RustReaderDrawing.cpp) supplies theme/layout and font services; Rust plans and paints QR modules on the borrowed surface, with native encoding via `QrUtils::encodeModules` and separate band preparation |
| Toolbar | `children/toolbar_owner.rs` and `children/toolbar_view.rs` own the session's toolbar slot, row window and publication. [`epub/toolbar_bands.rs`](../../rust/crates/xp-ffi/src/app/epub/toolbar_bands.rs) owns the panel receipts, their replay and the update that a panel baseline still needs | The same drawing leaves supply metrics, icons and painting |
| Footnote and dictionary lookup | `children/selection_owned.rs` owns one reader Page while it is needed, plus inline commands and an owned result; footnote returns an href to reader history | Typed leaves in [`RustReaderLookup.cpp`](../../src/activities/reader/RustReaderLookup.cpp) supply dictionary operations and popup metrics |
| Definition | [`DefinitionSession`](../../rust/crates/xp-ffi/src/app/epub/children/definition_owned.rs) owns navigation, history, input, render publication and results in a `StableOwner` | [`DefinitionPayload`](../../src/activities/reader/DefinitionPayload.h) retains native text, HTML and Page resources behind 15 typed leaves |
| Clippings | `children/clipping_activity.rs` owns the list and its eight-row preview window; App owns the session-independent clipping store | Storage and drawing leaves; the owned plain-text Definition entry opens details |
| Bookmarks | `children/bookmark_owned.rs` owns the list, bounded subtitle window and moved jump/rename results; the reader owns one record vector | Physical input, popup, drawing and whole-file storage leaves; rename opens the Rust keyboard |
| Text Settings | Settings and the reader push the same [Rust owner](../../rust/crates/xp-ffi/src/app/epub/children/text.rs). | [Native storage](../../src/activities/settings/TextSettingsStorage.cpp) holds the live popup and preview. The [list presenter](../../rust/crates/xp-ffi/src/app/epub/children/text/view/replay.rs) borrows the owner's commands and labels for replay. |
| Reader clipping and word selection | [Clip](../../rust/crates/xp-ffi/src/app/epub/children/clip.rs) takes the pending reader Pages, handles input and returns owned text and source ranges | Native leaves supply layout, touch, dictionary storage and popup services |
| Reader sync | [ManualSync](../../rust/crates/xp-ffi/src/app/epub/manual_sync.rs) owns the sync visit and Wi-Fi result. | [ReaderSync.cpp](../../src/activities/reader/ReaderSync.cpp) lends the native service adapters. |
| Definition selection | [`definition_selection.rs`](../../rust/crates/xp-ffi/src/app/epub/children/definition_selection.rs) packs up to three plain-selection Pages; the Rust [`Clip`](../../rust/crates/xp-ffi/src/app/epub/children/clip.rs) child owns input, borrowed Definition Pages and results | [`DefinitionPayload.h`](../../src/activities/reader/DefinitionPayload.h) retains the Definition text and Pages; [`RustEpubResources.cpp`](../../src/activities/reader/RustEpubResources.cpp) supplies the typed leaves, layout and popup services |

Definition is a Rust activity owner. `DefinitionOwner` holds one fallible
`StableOwner<DefinitionSession>` allocation, so native pointers into its payload
storage stay valid when the activity stack moves. `DefinitionOwner::drop` destroys
its native payload before `StableOwner` frees the allocation
(`rust/crates/xp-ffi/src/app/epub/children/definition_owned.rs:206-216`). The
application exits and drops the owner under RenderLock like every other Rust owner
(`rust/crates/xp-ui/src/app/mod.rs:183-215`). Details and PluginCatalog enter
through `xp_app_definition_open_native`
(`rust/crates/xp-ffi/src/app/definition.rs:138-158`); dictionary lookup
(`rust/crates/xp-ffi/src/app/epub/children/lookup.rs:74-78`) and the Rust clipping
list (`rust/crates/xp-ffi/src/app/epub/children/launch.rs:246-266`) construct the
owner through typed Rust entry paths.

`DefinitionSession` owns the current and pending query blocks, the 16-entry
history, selection position and published model. `DefinitionPayload` contains
current and candidate resource slots plus temporary plain-selection Pages.
Rust replaces embedded NULs with newlines and tries styled HTML layout up
to 16 KiB unless navigation requires plain text. It releases the source only
after successful layout. For plain text or
a fallback, [Rust](../../rust/crates/xp-ffi/src/app/epub/children/definition_plain.rs)
compacts HTML in place, prepares SD advances and wraps measured tokens into
line spans. The native `XP_DEFINITION_STORAGE` table lends the slot text and
manages line storage with the existing heap checks. Rust publishes the result
only after successful preparation and payload commit.

For plain selection, [Rust](../../rust/crates/xp-ffi/src/app/epub/children/definition_selection.rs)
borrows those spans under the render lock and packs up to three pages in visual
order with source byte ranges. The child borrows validated page arenas until
its result returns. Styled selection borrows the existing pages directly.

The 14 callbacks in
[`DefinitionPhysical`](../../rust/crates/xp-ffi/src/app/epub/children/definition_physical.rs)
cover lookup/plain/native construction, destruction, default-heap admission,
text release, payload release/find/commit, selection view/release, layout and header/body
drawing. Rust computes the body rectangle from layout facts. The layout query
also returns the last header-back hit; rendering uses `(-1, -1)` for no query.
Definition has no native activity class. `DefinitionSession` uses the 14 typed
callbacks in `DefinitionPhysical`
(`rust/crates/xp-ffi/src/app/epub/children/definition_physical.rs:46-84,90`) and the
payload storage in [`DefinitionPayload.h`](../../src/activities/reader/DefinitionPayload.h).

Lookup and recursive Definition navigation call the Rust dictionary engine
directly. The four native lookup leaves lend the selected folder, dictionary,
query and output objects. Rust owns index validation and rebuilding, search
sessions and definition decoding. It releases search files before loading data.
Lookup releases its background reader Page before opening Definition.
Application retains the lookup owner and its Dictionary until Definition and
any selection child have exited. The [Rust selection child](../../rust/crates/xp-ffi/src/app/epub/children/clip.rs)
owns input and results for both reader and Definition selections. The Definition
keeps its packed Pages live while the child borrows them. Under RenderLock,
[the selector](../../rust/crates/xp-ffi/src/app/epub/children/selection_render.rs)
borrows the snapshot, word bounds, packed page and command array from that child.
Only the snapshot and scene gate need the model lock.
[Rust selection resources](../../rust/crates/xp-ffi/src/app/epub/children/selection_resources.rs)
paint buffered pages, action labels and the footer. Rust ends the font frame after
refresh. On resident displays the last three command slots hold the replay
source. A selection error uses the [reader option request](../../rust/crates/xp-ffi/src/app/epub/option_popup/selection.rs)
over the displayed selection or its retained definition. A failed request leaves
the previous image in place. On return, the generic `with_result`
continuation destroys the child under RenderLock, restores and publishes the
parent, then unlocks before delivering the result. Only `ReaderChildResult::Clip`,
including cancellation, enters Definition selection processing; other child
returns, such as the frontlight panel, leave the viewer unchanged.

For buffered drawing, [Definition](../../rust/crates/xp-ffi/src/app/epub/children/definition_view.rs)
borrows the current styled Page arena or the wrapped plain spans under RenderLock.
Rust scans and paints the same rows with the reader font. The native header
and the separate band preparation and replay path retain their own resources.

Selection processing releases temporary Pages before heap admission and the
single source-to-owned-block copy. The Rust result owns its text until delivery
returns. The copy runs without RenderLock. Rust retains the new block for the
pending query and history. A cancelled selection releases temporary
Pages without changing the query. Definition completion delivers the owned
`DefinitionClosed` result through the same generic pop path, then lookup can
return to the reader. Footnote hrefs use the reader's existing history.

The clipping list fills the native plain-text payload synchronously under the
clipping-store operation lease and retains its list owner while Definition is
open. Closing or cancelling Definition redraws that same list; a rejected push
drops the pending owner before redraw. The
[Definition test guide](../../test/definition_session/README.md) distinguishes
actual-App result compositions, native geometry comparisons and manual Miri
negative/layout checks.

The `ReaderChromeListActivity` base and its final Bookmarks subclass are removed.
EPUB, TXT and XTC use the [Rust end view](../../rust/crates/xp-ffi/src/app/epub/children/end.rs).
The end owner lends up to four labels and storage for 16 commands. Rust prepares
the list, publishes the selection and hit layout under the input lock, then
refreshes while the band source is installed. Before teardown the reader keeps
the receipt and the book path in Rust
([end navigation](../../rust/crates/xp-ffi/src/app/epub/children/end_navigation.rs)).
A popup of the next load reads the folder again for the labels, samples the native
theme and uses the same single-line
[end rows](../../rust/crates/xp-ui/src/reader_chrome/list.rs) as the initial view. XTC and
EPUB each sample one mapped frame and run the Rust end-menu update under the
widget lock. Feedback and path construction follow unlock.
The [Details session](../../rust/crates/xp-ffi/src/app/catalog/details/page.rs) owns the
catalog text, preview layout, hit banks and More action. Its [display resources](../../src/activities/util/DetailsSurface.cpp)
hold the first HTML page, cover and X3 replay receipt.
The [frontlight panel](../../rust/crates/xp-ffi/src/app/frontlight.rs)
owns the sheet, its published hit bank and the order of settings and light changes.
[Native leaves](../../src/activities/util/FrontlightPanelActivity.cpp) lend settings fields
and icon masks, set warmth and promote the next parent refresh.

The scene contracts below apply to scene-based activities. The reader uses the
[policy boundary](#reader-policy-boundary) described separately.

## Clipping store compatibility boundary

App owns one fallible clipping-store allocation, independent of the reader session.
Rust owns the index, file codecs and persistence; the stateless
`ClippingStoreFacade` forwards native operations to that owner and copies records
and text into caller storage. Native consumers include the following.

| Native caller | Facade entry  |
| --- | ---  |
| WebDAV and web file jobs | Move and delete  |

Files and Library call the Rust clipping store directly when deleting a book.
Files also calls it for rename.
Manual and sleep sync call the same [Rust transaction](../../rust/crates/xp-ffi/src/app/clippings/transfer.rs)
through `xp_sync_clippings`. [ClippingSync](../../src/clippings/ClippingSync.cpp)
lends the HTTP client, request buffer and text storage. Rust clears the deletion
journal after all deletions succeed, then clears pending flags after all uploads
succeed. A retry starts at the first row of the unfinished batch. Each store
operation releases its lease before the next HTTP request.

Facade mutations check render lock ownership. They borrow the
caller's protection or acquire and release their own guard. A different task's
lock is never borrowed. The store operation lease remains required in either
case. Metadata and storage-only facade entries retain their separate service
access rules.

## Storage and publication

The owner lends command, text and interaction arrays to a scene builder. The
limits are 256 commands of 32 bytes, 4,096 text bytes, 64 interaction records of
24 bytes and eight nested clip/translation scopes. These limits are ceilings,
not a default allocation. Each screen chooses smaller storage and checks the
builder result before painting. Strict arena overflow invalidates the whole build.
The reader Percent picker uses a separate narrow interval entry with 18 inline
commands: it reports dropped drawing commands while still publishing the full
interaction table. Its exhaustive host bound covers all normal drawing states.

The Rust reader loop checks the touch menu gesture before button releases
and gives a deferred page retry priority. For an XTC chapter menu it borrows
the book’s chapter rows and selects the first inclusive range containing the
current page, falling back to the first row. The Rust child copies the list
state. Cancel leaves the page alone. A selection returns its start page.

XTC allocates its arena once on entry, fallibly, and releases it on exit. On C3
it contains 78 commands, two 32-hit buffers, four borrowed hint pointers and a replay binding.
Chapter names stay in the immutable book table and
there is no per-chapter UI allocation. A message borrows its owned string and
uses two stack commands, with no new heap allocation.

`view` takes state by value and returns layout feedback separately. The C ABI
leaves state and output descriptors unchanged on failure; scratch arrays may
have changed. The adapter accepts the next viewport and publishes hits only
after successful painting. A short model critical section protects snapshots,
updates and publication. Layout, font services, painting and synchronous panel
refresh run outside that section. RenderLock still protects activity lifetime
and the drawing surface. Input never takes it. A failed build or paint rejects activation, clears pending gestures and leaves
the previous frame displayed. Back remains available for the host-fixture adapter; Home preserves its existing suppressed-Back behavior. A successful publication
restores routing after held-over input has been released. Rejection arms suppression
for all buttons and touch. The first loop keeps only held inputs suppressed through
their release. A fresh gesture arriving between failure and that first loop may be
consumed, even if rendering has already recovered. An empty frame clears suppression;
after a consumed gesture is released, the next gesture works. Navigation effects run after unlocking.

XTC alternates its hit buffers: the displayed table stays immutable while the
next table is built. Rust commits the displayed viewport without replacing current selection,
held-repeat or touch state. A navigation revision distinguishes scroll requests
included in the rendered snapshot from scroll requests after a new selection;
only consumed requests are removed. Input arriving during layout remains pending
for the next render. No snapshot queue or per-frame
allocation is needed; each interested input frame is applied immediately.

Scene descriptors are borrowed views, not owning containers. Their arrays and
resource tables must remain live and immutable across validation, painting and
any subsequent strip passes. The published interaction table must stay live
until replacement or screen exit. Reusing a scratch array requires the owner's
render lock; a frozen overlay parent requires separate retained storage.

### Shared scene and list policy

`xp_ui::runtime::SceneGate` stores four bytes in each participating owner
(`rust/crates/xp-ui/src/runtime.rs:18-22`). The host-fixture `RustActivityAdapter`
calls the checked `xp_ui_scene_gate_*` bridge
(`src/activities/RustActivityAdapter.cpp:125,147,150,176`); shipping Rust owners,
including Menu and Chapters, call the typed methods directly
(`rust/crates/xp-ui/src/runtime.rs:40-93`). Rejection suppresses activation, including when
painting recovers before the next input frame. Current publication clears failure
but keeps held controls suppressed through release. Stale publication requests
another paint without marking a successful frame as failed. Callers retain their
own Back and custom cancellation behavior, model locks and resource lifetimes.

Mutate the gate under the caller's model lock; the gate does not synchronize
access itself. If an action waits for a render, resource or text lock after
admission, recheck admission after that wait, before acting. A render may reject
the scene during the wait. The host-fixture adapter uses `rustSceneRejected()`;
owned Chapters evaluates `ListPublication::input` under its model lock after
resource access, so its gate sees any intervening rejection.

[Books and the firmware picker](../../rust/crates/xp-ffi/src/app/files/device.rs)
share the App session owner and `app/row_presenter.rs`. Hold the
render token, then the row resources, then the model lock. Snapshot the model
and release its lock before measurement or paint. The renderer borrows only
the visible rows. It stages a receipt for the source, generation, commands,
cuts and resolved labels. Only the matching publication enables hits. A stale
result schedules another paint. A closed visit cannot publish. Home and reader returns
use the Files launch. The SD update session pushes the Files picker directly
(`rust/crates/xp-ffi/src/app/updates/mod.rs:194-195`); no shipping caller sends
`XP_APP_PICK_FIRMWARE`, and the host fixture uses it
(`test/ui_updates/native_oracle/SdFirmwareUpdateActivity.cpp.txt:26`).
Rust delivers the selected path or cancellation after popping the picker.
[FilesPhysical.cpp](../../src/activities/home/FilesPhysical.cpp) supplies the
directory handles, sort order, popup widget, labels and icon resources.

`runtime::next_capacity` computes the next list command capacity; it does not
allocate. Native `ReaderChromeCommands` and owned `children::Commands` release
the old allocation before growing and retain the requested capacity even if
allocation fails. A later reserve retries that request. Files starts at 32
and grows by 16. When that allocation fails it resets the request and tries an
increase of 4 instead. Library starts at 48 and TextSettings at 32. Both grow by 16.
ReaderChrome chooses its initial capacity by screen, including 40 for Bookmarks.
These list buffers stop at 128 commands. Settings keeps its separate initial
8/16/24/32/48 choices and unclamped +16 retry loop: starts at 8 or 24 reach 120
and reject 136, without a 128-command attempt. Keyboard
retains its independent doubling buffers, allocates replacements before releasing
the old buffers, and keeps the scene's 8 KiB command ceiling. Keyboard and utility
dialogs do not use reader-list preparation.

`reader_chrome::runtime::ListRequest::prepare` borrows a model snapshot, theme,
resources and owner scratch. It applies the existing nine-pass follow rule and
returns `PreparedList` with the finished command count and refresh choice,
without painting or publishing. The checked FFI writes both into its scene;
owned callers draw without refreshing, publish, then use that refresh choice.
A capacity retry begins
from the same snapshot. Callers paint only a completed scene, validate the
current revision and publish through their model; pending scroll is consumed
only once. Resource descriptor, window and generation checks remain required.
No shared dispatcher owns per-screen command, hit or theme scratch.

`sampleReaderChildTheme` in `RustReaderDrawing.cpp` samples native geometry and
current font facts. `ThemeFacts::compose` applies bookmark help-font, touch row-height
and spacing choices in Rust; the retained native sampler calls
`xp_ui_reader_theme_compose`. Toolbar keeps its own safe rectangle and row
minimum. The 12-byte facts value is local preparation storage, with no settings
cache. [Rust](../../rust/crates/xp-ffi/src/app/header.rs) paints the buffered
Home, list and QR headers using the active theme and one battery and clock
sample. Menu and Chapters use the theme header rectangle. Other lists and QR
use the command rectangle. The band owners still capture the header during
preparation and replay the saved sample. Native code supplies `UITheme`,
its SDK storage and font services.
The [Rust button-hint painter](../../rust/crates/xp-ffi/src/app/hints.rs) maps
App and EPUB labels to physical keys, rotates the QR clip and paints the active
theme in portrait. Both immediate and prepared labels fit within the box width
minus eight pixels. They center within its width minus one pixel and use the
font ascender plus two pixels for line spacing. Native presentation helpers still
use their theme's button painter
(`src/components/SimpleScreenPresentation.cpp:95-99`).
Menu, Chapters, Clippings and Bookmarks use the typed `RowSlot` codec;
the native Bookmarks row-resource codec is removed. Physical refresh timing and resource-release order stay at each
caller, including the update session's release-text-before-publication sequence
(`rust/crates/xp-ffi/src/app/updates/paint.rs:133-141`,
`src/activities/settings/UpdateCanvas.cpp:506`).

On non-touch screens, nonempty Bookmarks and Clippings lists reserve a help
line. The Rust list painter uses the App theme snapshot for the fixed tiny
font, content padding and oriented width. It truncates to the padded list
width, centers on the full screen and sends one terminated line to the App
text painter. The separate C3 list receipt still uses the native help stamp
for recording and replay.

Native callers still use these bridges.
`xp_ui_scene_gate_*`, `xp_ui_command_next_capacity` and
`xp_ui_reader_theme_compose` retire only when their last actual native callers
retire. Rust owners already call the typed functions directly. Keep the common
theme sampler for native presentation helpers including EndOfBookOptions
(`src/activities/reader/EndOfBookOptions.cpp:71`). Retiring
native Bookmarks alone does not remove those consumers. Keep reader/XTC
exports and physical drawing services for as long as their callers remain.

## Drawing and resources

See [the display rules](../../.agents/rules/display.md) for C3 band lifetimes,
deferred transfers and capture. Framebuffer loans apply to buffered profiles.

In shipping builds, Rust-owned screens call `app::scene::paint` directly. It
borrows the current `XpPageTarget` through `xp_native_render_target`. Rust supplies
the same clear and text callbacks to `xp_ui::ffi::render` for ordinary scenes and
simple-screen comparisons. A strip clear fills only its active rows. A full clear
records into an active plan or resets the canvas and fills the framebuffer. The
shipping `XpAppResources` table has no `paint_scene` callback. Native-origin screens use `GfxRenderer::drawUiScene` and
`xp_ui_render` to enter the same renderer.

[App text](../../rust/crates/xp-ffi/src/app/text_paint.rs) intersects the clip on
a local target, fits and aligns the lines and draws or records glyphs. During
preparation it packs the lines and resolved origins into the same ordered
label storage as native chrome. Replay consumes one slot per label, even for empty text.
A zero line limit paints one run at the given origin with the full style. Recorded
SD titles keep the first overflow metrics for the next fit. The test-only App
table still lets host fixtures intercept text commands.

Geometry uses `xp_core::strip::Strip`, including orientation, clipping and strip
origins. The target lends the existing framebuffer or active band; it allocates
no framebuffer or arena. The native loan reports whether a font cache is bound;
the Rust scene entry reads its scan state directly after the loan returns. Page
loans still let the Rust page owner supply that state.

Physical clear/text services and resource bindings have separate contexts.
Resource validation and painting call their bindings directly, without a native
forwarding callback. All validation precedes the first pixel write. Publication,
resource locks and caller-selected refresh order remain with each screen.

Paint values are black, white, light dither and dark dither (0 through 3).
Rounded-corner masks use top-left 1, top-right 2, bottom-left 4, bottom-right 8;
zero means all four. Omitted rounded stroke corners follow the existing
GfxRenderer behavior, including omitted edge segments. Line commands store an
endpoint delta in `rect.w/h`. Line width repeats the path at successive y offsets,
matching the native renderer; zero retains the one-pixel default. Rectangle
strokes use their own inward stroke width.

Text uses the existing font IDs, metrics, bidi, fallback and glyph services.
`max_lines == 0` paints at the recorded glyph origin; positive values use the
existing SDK text-box service. XTC hint labels also reuse its existing font
layout helper. These services remain C++ facades over the existing Rust text
code. SDK components still call Rust for measurement. Application
text/chrome policy is not moved by the direct scene entry. The EPUB page status
bar uses a separate render path, so removing the scene round trip does not
remove warm-turn status work.

Resource commands hold a handle and generation. The owner validates every
resource before the first pixel changes, then paints it synchronously. A
resource may represent immutable text, a bitmap/icon or an existing page arena;
page contents are not expanded into per-glyph scene commands. Callbacks cannot
retain borrowed pointers, reenter the UI runtime, or change scene/target
metadata. Paint callbacks may write framebuffer pixels: the Rust mutable
framebuffer loan has ended before they run. Resource validity must remain
stable throughout the call.

`xp_ui_render_layers` accepts up to four `XpUiLayer` bindings in painter order.
Each binds a frozen scene to its own borrowed `XpUiPaint` services/context, so
identical local handles may name different resources in parent and popup. It
validates every binding before painting any layer. Rust's `draw::Layer` has the
same ownership contract. All layers share the supplied pixel target.

Clear, text and resource callbacks receive the target explicitly. Rust owners
borrow the already active renderer target. For a native caller supplying an
alternate band, the GfxRenderer overload binds that band for the entire call so
font and resource painters use the same storage as geometry. The supplied
target must match the renderer's dimensions, orientation and render mode;
its band storage, origin and clip may differ. The previous target/clip is restored
on return. Resources must use this bound renderer or the supplied target rather
than a separately captured framebuffer. `xp_ui_hit` searches hits in
reverse painter order and rejects stale generations. Inherited-release
suppression remains with the relevant screen model; global gesture ownership belongs to the Rust app.

## Input dispatch

`XpUiInput` carries named bits for all 15 mapped buttons (press, release and held),
touch press/release/held coordinates, all four swipe directions and wrapping
millisecond timestamps. It reads the existing frame, never polls hardware again.

Each Rust screen exposes `XpUiInterest`; the adapter consults it under the short
model lock, without RenderLock. Press/release masks, touch flags and swipe bits
select immediate work. A held mask can require a minimum held duration and a
repeat deadline; with an empty held mask, an enabled deadline requests a timer
tick without input. Deadlines must be within half the unsigned timer range.
Rust supplies the interest and owns repeat/hold policy. The adapter only samples,
serializes updates and publishes completed layout. XTC requests navigation
press/release, Back/Confirm release, touch edges, vertical swipes, and held
navigation after 500 ms at the existing repeat cadence. The static message
screen requests no input or timer work.

`xp_ui::catalog::driver` routes OPDS, plugin and Hub input. The server list
offers its format popup the frame first. After scene admission, the adapter
asks Rust whether to probe for a long touch, since the SDK consumes the
contact on success. Ordinary input and transfer cancellation use the same
published hits. The driver borrows them under the model lock and returns the
action, redraw flag and feedback together. The adapter delivers feedback
before the family action, outside the lock.

`xp_ui::catalog::presentation` builds the scene from borrowed rows and chooses
the progress window. Buffered paints can reuse the window only within a
download visit. Band paints also need the renderer to verify the pixels outside
the window. The adapter holds the render lock, then the recursive resource lock,
then the model lock for snapshots and publication. It releases the resource
lock before waiting for the panel.

For detached replay, Rust packs labels into the retired hit and layout storage
and the unused command tail. It asks the renderer for a clipped single line
when needed and measures any remaining overflow before requesting one allocation.
The commands keep their original handles through display. Rust then replaces
text handles with pointers to flash or visit storage. Replaying the Hub prompt
builds its commands over this detached base and checks the recorded count.

For the OPDS browser, plugins and Hub, `xp_ui::catalog::network` selects the
next child, retry, transfer or exit action. The native Wi-Fi facade and the borrowed
keyboard descriptor enter the existing Rust app owners. The parent consumes
their results after the child closes. Transfer callbacks sample mapped input
once, route released touches through the same adapter and publish progress
under the model lock. The native host releases font caches under the render
lock before sampling TLS memory. The server list and editor have no network
exit action.

Only matching catalog kind, mode and popup snapshots can publish. A successful
paint consumes the snapshot's scroll. On X3 the adapter closes routing while
it reuses the hit buffer for replay data. A failed paint clears transient
gestures and leaves routing closed until a current scene succeeds.

## Invalidation and verification

An update returns an effect and a repaint flag. Screens conservatively rebuild
the whole scene; damage rectangles are not exposed across the ABI. Messages retain their caller-selected refresh mode and XTC
requests FAST, including the existing renderer's one-shot promotion behavior.

Run `cargo test -p xp-ui` from `rust` and the `ui_runtime_*` CTest cases. The tests
compare frozen SDK list geometry, glyph origins, C++ integer widget pixels and
message placement; they also cover strip equivalence, input transitions,
resource validation, overlay failure and C/Rust ABI layout. See the [verification rules](../../.agents/rules/testing-debugging.md) for emulator and device checks.

## Reader policy boundary

`EpubSession` in `rust/crates/xp-ffi/src/app/epub/` owns the EPUB session's scalar
state, lifecycle, input decisions, page movement, menus, child-result intents and
render sequencing. Its modules call ordinary Rust methods directly. The shared
`reader::input`, `reader::render` and `reader::values` helpers remain available to
EPUB and XTC where needed; the retired EPUB-exclusive service dispatch is not the session boundary.

`src/activities/reader/RustEpubResources.cpp` implements the typed physical leaves
in `rust/crates/xp-ffi/include/xp_epub_session.h`. The session owns its loaded
`ReaderBook` and `ReaderSection` in Rust, including metadata, cache, load and
incremental Chapter build resources. Child and sync queries read the Rust book
directly; the Rust-owned image extractor borrows it for lazy extraction. Native
facade composition remains only in explicit comparison fixtures; normal host
sessions share the shipping ownership path. Rust's `page_owner` owns reader
Pages and Page metadata. C++ retains the preview byte array, dictionary Pages, borrowed
Page facades for retained native consumers and physical leaves, including file
implementations, stores and font/display services. Rust owns Menu, Chapters,
Percent, QR, Toolbar, Footnote Lookup and reader clipping, plus the native-backed
Definition entry; native
drawing leaves supply their theme metrics, font preparation and painting. Rust
owns the inline render frame, prewarm storage, plane/scratch buffers
and optional strip storage, including source/plan loans and cleanup. Physical
leaves perform native font, paint and display operations. In `XpEpubPhysicalQuery`,
`WIDTH` is the panel width in pixels; `WIDTH_BYTES` is the row stride in bytes
(equal to width / 8 on current panels). See
[Reader Page ownership](rust.md#reader-page-ownership)
for Page lifetimes and [Reader book ownership](rust.md#reader-book-ownership)
for book lifetime, cache locking and teardown.

The [XTC session](../../rust/crates/xp-ffi/src/app/epub/xtc.rs) retains its parser,
page, pending retry and chapter result. Back precedes touch and button turns.
A completed turn publishes the page before saving its zero-based index as four
little-endian bytes. A deferred turn leaves the refresh counter and file alone.
[Resident replay](../../rust/crates/xp-ffi/src/app/epub/xtc/resident.rs) remembers
the displayed page and status sample. A detached consumer owns the path, title
and ink mask so sleep can redraw after the session closes.
[The replay rows](../../rust/crates/xp-ffi/src/app/epub/xtc/rows.rs) and
[their physical half](../../rust/crates/xp-ffi/src/app/epub/xtc/physical.rs)
supply that page again for a mono or gray refresh.
EPUB, TXT, Markdown and the
existing non-image fallback use `EpubSession`. Empty paths open Files, and BMP,
PNG, JPG and JPEG paths retain their bitmap route. Extension matching remains
case-insensitive.
The retained native resource bridge is a real lifetime and allocation boundary;
moving session policy does not move all resource storage into Rust.

ModelLock protects bounded scalar state reads and publication. It permits no
allocation, reference-count changes, storage, logging, blocking locks or physical
callbacks. Model borrows end before calling a physical leaf. `ResourceAccess`
represents access under the existing nonrecursive RenderLock. A render borrows
its caller's held lock; a loop operation acquires and releases a token at its
resource access boundary. Helpers receive that access rather than reacquiring the
lock. They recheck live Section/Page resources after acquisition. Published scalar
facts can be read without touching those live owners; live text, offsets
and Page operations require resource access. The EPUB page cursor is Rust state.

Render entry declines work until the owner is ready. A render uses a scoped frame
and publishes its scalar results without overwriting input queued during that
frame. No model or mutable frame borrow may survive a callback. Pending owner
discard releases only its acquired components; an entered owner's exit performs
base exit and book teardown before component destruction. It must not clear an
active owner's shared stores when discarding an unentered replacement.

Borrowed text is consumed synchronously at its leaf or result boundary. Rust-owned
Chapters and Toolbar read TOC rows under resource access and copy labels into
their bounded owner-held windows. Drawing borrows those windows for the current
paint; it does not retain the book's borrowed row source. Retained native
consumers may still borrow the current chapter title or facade row data; any
text they keep beyond the call must be owned. The result lifetime above requires
the same copy-before-retain rule.

The scene input rule above does not redefine reader resource-lock scopes. The
[reader lifecycle oracle](../../test/reader_lifecycle/README.md) distinguishes
frozen historical traces, ordinary-method tests and App composition tests. Those
host checks do not establish target stack, heap, input timing or hardware
qualification.
