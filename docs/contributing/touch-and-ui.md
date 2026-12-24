# Touch and UI Development

Crust runs on touch devices (Seeed Sticky, M5Stack Paper Mono and Xteink X4 Pro) alongside the button-only Xteink X3/X4. Every screen must work with both input styles.

New screens use the [Rust UI runtime](rust-ui.md). Screens are Rust owners: Rust owns state, layout, input policy and navigation. Native presentation helpers retain resource bindings, band replay and publication for the screens they serve; `RustActivityAdapter` remains only as the host-fixture adapter (`src/activities/RustActivityAdapter.h:12-14`, [activity manager guide](../activity-manager.md#rustactivityadapter-and-native-presentation-helpers)). Home, Files, the keyboard, Wi-Fi selection, network mode selection, Settings, updates, the catalog shell and USB, the EPUB session and its Menu, Chapters, Percent, QR, Bookmarks, Clippings, clipping selection, dictionary lookup/Definition and Footnote children are Rust owners; the session also owns Toolbar. Use the existing Rust family host when it fits the screen. Rust-owned screens paint through the direct Rust scene entry (`app::scene::paint`); native presentation helpers enter the same renderer through `xp_ui_render` (`lib/GfxRenderer/RustUiRenderer.cpp:116-122`). FreeInkUI still supplies shared resource painters and supporting C++ components (`src/components/OptionPopup.h:338`).

## Picking the right host

| Your screen is... | Use | In-tree reference |
|---|---|---|
| A Settings section | Rust session with the painted list host | [Section](../../rust/crates/xp-ffi/src/app/settings/section.rs) |
| A Settings child or section | Rust section visit | [`section.rs`](../../rust/crates/xp-ffi/src/app/settings/section.rs) |
| Books and the firmware picker | Rust session and row presenter | [Files](../../rust/crates/xp-ffi/src/app/files/device.rs) |
| A library list | Rust session with the shared row presenter | [`Library session`](../../rust/crates/xp-ffi/src/app/library_list/session.rs) |
| Wi-Fi selection | Rust `StableOwner` | [`wifi_owner`](../../rust/crates/xp-ui/src/network/wifi_owner/mod.rs), [`app/wifi`](../../rust/crates/xp-ffi/src/app/wifi.rs) |
| A download or update screen | Rust update session with `UpdateCanvas` | [Update flow](../../rust/crates/xp-ffi/src/app/updates/flow.rs) |
| A modal picker in a native resource owner | `OptionPopup` | [`OptionPopup.h`](../../src/components/OptionPopup.h) |
| A separate Yes/No dialog | `dialog::xp_app_dialog_push` | [Update confirmation](../../rust/crates/xp-ffi/src/app/updates/mod.rs) |

Layout and input must use the same published geometry. The Rust runtime guide describes the model lock, resource lifetime, scene rejection and publication contracts.

## Remaining C++ hosting stack

The following describes the remaining C++ hosts. For new screens, use the Rust hosts above. The reader Percent dialog is owned by [`children/percent.rs`](../../rust/crates/xp-ffi/src/app/epub/children/percent.rs); its narrow interval view shares the Rust utility widget formulas and publishes its own input geometry. See the [reader child ownership map](rust-ui.md#reader-child-ownership).

`UiAppHost` ([src/components/UiAppHost.h](../../src/components/UiAppHost.h)) owns what every FUI screen shares: the font-bound render target, the `FreeInkApp`, and the `uiReady` handshake that lets the loop task route touch snapshots against the interaction table the render task rebuilds. Never re-implement that handshake; it is a cross-task protocol and lives in exactly one place.

The C++ list base classes (`UiListActivity`, `UiTabListActivity`) are gone, and no native list or tabbed-list screen remains. Shipping lists are Rust owners using the shared Rust list scenes; `RustActivityAdapter` is the host-fixture adapter. See [the Rust UI guide](rust-ui.md#shared-scene-and-list-policy).

### Rules that apply to every FUI screen

- Register actions with `app.on(...)` in `onEnter` (after `resetUi()` for direct `UiAppHost` users). Handlers receive a `void* user` you cast back to the activity.
- Handlers that leave the current screen call `app.clearTapFlash()` first.
- Theme tokens are shared and bound by `resetUi()`; never call `app.setTheme` yourself. Metrics flow from the active UITheme through [`UIThemeTokens.h`](../../src/components/UIThemeTokens.h), including the per-board bezel insets that keep scrollbars visible.
- `TextStyle.maxLines` defaults to 1 and truncates with an ellipsis. Set `maxLines` explicitly on any dialog headline or message that can wrap.
- Avoid per-row allocations on repaint. A local `std::vector` in `buildScreen()` allocates and frees on every repaint even with `reserve()`. For bounded lists, reuse activity-owned row storage, reserved or fixed-size when data loads. Keep the backing storage alive for rendering; do not retain FUI `props` across renders.

### Component inventory

All under `freeink-sdk/libs/ui/FreeInkUI/include/components/`:

| Category | Components |
|---|---|
| Controls | `button`, `checkbox`, `slider`, `progress-bar`, `header` |
| Lists | `list` (virtualized), `table`, `dropdown`, `radio-group`, `setting-row`, `toggle-row`, `stepper-row` |
| Keyboard | `keyboard` (Latin, Cyrillic and Hebrew layouts), `key-grid` |
| Overlays | `popup`, `option-dialog`, `context-menu`, `message-panel`, `toast` |
| Bars | `status-bar`, `tab-bar`, `reader-chrome`, `battery-indicator`, `gesture-bar`, `tap-zones` |
| Media | `book-card`, `cover-grid`, `cover-carousel`, `metric-card` |
| Text | `text-field`, `text-area` |

### Keyboard ownership and launch compatibility

`KeyboardEntryActivity` is a C++ namespace that supplies keyboard layouts, view
layout and chrome (`src/activities/util/KeyboardEntryActivity.h:15-20`). Rust
owners launch the keyboard through `keyboard::launch` and `keyboard::launch_from`
with an `XpAppKeyboardLaunch` descriptor
(`rust/crates/xp-ffi/src/app/keyboard.rs:477-488`); `keyboard::create` copies the
title and initial text, calls `xp_keyboard_launch` and pushes the Rust owner
(`rust/crates/xp-ffi/src/app/keyboard.rs:440-489`). Rust owners are the only
shipping launch callers; `xp_app_keyboard_push` remains only as a host-test entry
(`rust/crates/xp-ffi/src/app/keyboard.rs:589`,
`rust/crates/xp-ffi/src/app/keyboard_tests.rs:615`). The Rust keyboard owns
editing, input, scene storage, publication and the result. Its native
`KeyboardHardware` (`src/activities/util/KeyboardEntryActivity.h:23-41`) holds the
text mutex and, on X3, the display receipt until the owner drops.

[KOReader settings](../../rust/crates/xp-ffi/src/app/ko_settings.rs) calls
`keyboard::launch` and saves an accepted edit when the child returns.

| Caller | Launch sites | Use |
|---|---|---|
| [Library session](../../rust/crates/xp-ffi/src/app/library_list/session.rs) | 379 | Search |
| [Catalog shell](../../rust/crates/xp-ffi/src/app/catalog/shell.rs) | `Shell::launch_search` | Online catalog search |
| [OPDS book browser](../../rust/crates/xp-ffi/src/app/catalog/opds/acquire.rs) | `Opds::prompt` | LCP passphrase |
| [OPDS server editor](../../rust/crates/xp-ffi/src/app/catalog/editor.rs) | `Editor::push` | Six server fields |
| [OPDS server list](../../rust/crates/xp-ffi/src/app/catalog/device.rs) | `Screen::activate` | Download folder |

The OPDS visits use `keyboard::launch_from` to preserve the native constructor’s
allocation behavior. An accepted field writes the server file immediately.
An accepted download folder writes Settings. Cancellation leaves both unchanged.

[Files](../../rust/crates/xp-ffi/src/app/files/mod.rs) pushes the keyboard from
`Child::Keyboard`. Its result handler keeps the original path and extension
until the keyboard returns and drops the pending rename on cancellation.

Bookmarks passes a borrowed rename descriptor to `keyboard::launch`.
The outlined result receiver moves the keyboard text block directly
into final bookmark name storage after destruction, publication and unlock.
See the [Rust UI guide](rust-ui.md) and
[keyboard witnesses](../../test/keyboard_oracle/README.md).

---

## Global gestures: do not reimplement these

Three gestures are handled once, for every screen. Screens and native leaves must not add their own edge-swipe handling:

| Gesture | Trigger | Where it is handled |
|---|---|---|
| Back | Right-swipe starting in the left 25% of the screen | Folded into `Button::Back` (`src/MappedInputManager.cpp:319-338,388`), so existing Back handling already fires |
| Home | Up-swipe starting in the bottom 14% | Rust app dispatch through `ActivityManager::loop()` returns to Home (`rust/crates/xp-ffi/src/app/mod.rs:916-978`) |
| Menu | Down-swipe starting in the top 14% | Screens with a menu ask the shared input query, which maps it with `wasMenuGesture()` (`src/activities/reader/ReaderUtils.h:161-162`); the reader does this |

Because the back gesture arrives as `Button::Back`, existing Back handling gains back-swipe support with no screen change.

---

## Legacy bridge helpers (do not use in new code)

`MappedInputManager` still exposes raw touch accessors. The shared input adapters consume them internally (via `touchSnapshotFrom` in [`UiAppHelpers.h`](../../src/components/UiAppHelpers.h)); screens and native leaves should not call them directly.

| Helper | Status |
|---|---|
| `wasScreenTapped` / `wasScreenTouchDown` / `isScreenTouchHeld` | Consumed by the FUI snapshot builder. Direct use only where an existing surface owns the input frame |
| `rowTouch` | Legacy row band math; no current activity caller |
| `wasSwipe()` | Raw swipe direction, for behavior beyond the global gestures (reader page turns) |
| `hasTouch()` | Still fine anywhere: gate touch-only chrome (on-screen Cancel/OK pairs) on it |

The `wasListItemTapped` / `wasListItemTouchedDown` helpers from the button-era bridge have been removed; the current list families route input in Rust against published geometry. If you are porting a branch that still calls them, use the relevant Rust UI family host.

As with all input: never call the SDK `InputManager` or read GPIO directly. The HAL rule from the main guide applies to touch too.

---

## Building and testing on other devices

Select a checked-in environment from `platformio.ini` before creating a local
profile. The [candidate matrix](../../.github/workflows/release_candidate.yml#L16) covers these profiles:

| Device | Development environment | MCU |
| --- | --- | --- |
| Xteink X3 / X4 | `default` | ESP32-C3 |
| Seeed reTerminal Sticky | `sticky` | ESP32-S3 |
| Xteink X4 Pro | `x4pro` | ESP32-S3 |
| Xteink X4 Classic | `x4c` | ESP32-S3 |
| M5Stack Paper Mono | `papermono` | ESP32-S3 |
| Metalio E-Ink 4 | `metalio_eink4` | ESP32-S3 |
| EEGO A4 | `eego_a4` | ESP32-S3 |
| OnePage | `onepage` | ESP32-C61 |
| Onyx BOOX Picco | `picco` | ESP32-S3 |
| Waveshare ESP32-S3-ePaper-3.97 | `ws397` | ESP32-S3 |

Build with `pio run -e <environment>`. X3 and X4 share a binary with runtime
board selection; different MCU families require separate binaries. Check the
current workflow matrices before claiming build coverage or published assets.

The [FreeInk SDK profiles](../../freeink-sdk/libs/hardware/BoardConfig/include/BoardConfig.h)
cover additional hardware. An SDK profile does not by itself establish
Crust release support or hardware verification. The Rust build selects
C3, C61 or S3 targets. Classic ESP32 profiles such as M5Paper v1.1 lack
a configured Rust target (`scripts/build_rust.py:27` through line 41).
Check the [local override rules](../../.agents/rules/environment.md#platformiolocalini-personal-overrides)
before experimenting with a profile.

Check the profile's flash mode, device flags, board dependencies and
logging options. The shared C3 build enables both device profiles
(`platformio.ini:346-347`). Button tests exercise common actions. Check
touch zones and gestures on a touch device when scheduled.
