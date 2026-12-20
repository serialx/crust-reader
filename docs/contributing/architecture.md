# Architecture Overview

Crust Reader combines Rust and C++ on FreeInk boards. The diagrams show the C3 path. See [display contracts](../../.agents/rules/display.md) for controller differences.

At a high level, it is firmware that uses an activity-driven application architecture loop with persistent settings/state, SD-card-first caching, and a rendering pipeline optimized for e-ink constraints.

## System at a glance

```mermaid
graph TD
    A[Hardware: ESP32-C3 + SD + E-ink + Buttons] --> B[freeink-sdk]
    B --> C[lib/hal wrappers]
    C --> D[src/main.cpp runtime loop]
    D --> E[Activities layer]
    D --> F[State and settings]
    E --> G[Reader flows]
    E --> H[Home/Library/Settings flows]
    E --> I[Network/Web server flows]
    G --> J[lib/Epub parsing + layout + hyphenation]
    J --> K[SD cache in .crosspoint]
    E --> L[GfxRenderer]
    L --> M[E-ink display buffer]
```

## Runtime lifecycle

Primary entry point is `src/main.cpp`.

```mermaid
flowchart TD
    A[Boot] --> B[Init GPIO and optional serial]
    B --> C[Init SD storage]
    C --> D[Load settings and app state]
    D --> E[Init display and fonts]
    E --> F{Resume reader?}
    F -->|No| G[Enter Home activity]
    F -->|Yes| H[Enter Reader activity]
    G --> I[Main loop]
    H --> I
    I --> J[Poll input and run current activity]
    J --> K{Sleep condition met?}
    K -->|No| I
    K -->|Yes| L[Persist state and enter deep sleep]
```

In each loop iteration, the firmware updates input, runs the active activity, handles auto-sleep/power behavior, and applies a short delay policy to balance responsiveness and power.

## Activity model

The Rust application owns the activity stack, Home and the EPUB session. Native
activities derive from `src/activities/Activity.h` and join that stack through the
legacy activity boundary. A pushed child keeps its parent alive until the
stack changes again. See [application ownership](rust-ui.md#application-ownership).

- `onEnter()` and `onExit()` manage setup/teardown
- `loop()` handles per-frame behavior
- `skipLoopDelay()` and `preventAutoSleep()` are used by long-running flows (for example web server mode)

Top-level activity groups:

- `src/activities/home/`: home and library navigation
- `rust/crates/xp-ffi/src/app/epub/`: EPUB/TXT/Markdown session policy
- `rust/crates/xp-ffi/src/app/epub/children/`: Rust Menu, Chapters, Percent, QR and Toolbar owners
- `src/activities/reader/`: XTC drawing services, retained native children and physical reader services. See the [ownership map](rust-ui.md#reader-child-ownership)
- `src/activities/settings/`: settings menus and configuration
- `src/activities/network/`: Wi-Fi selection, AP/STA mode, file transfer server
- `src/activities/boot_sleep/`: boot and sleep transitions

## Reader and content pipeline

Reader launches enter the Rust application. Reflowable books use its `EpubSession`;
XTC and XTCH use a [Rust XTC session](../../rust/crates/xp-ffi/src/app/epub/xtc.rs).
The [reader policy boundary](rust-ui.md#reader-policy-boundary) describes Rust policy ownership and native resource lifetimes.
The reader owns one Rust `ReaderBook` for metadata, cache setup and resource
lifetimes, and one Rust `ReaderSection` for cache/build/Chapter lifetime. Child
and sync queries read that Rust book directly; the shipping reader has no native
`Epub` facade. Normal host sessions use the same ownership path; explicit native
comparison fixtures construct their own borrowed facade.
Rust's `page_owner` owns reader Pages and Page metadata. Native `Page` remains
for dictionary/preview Pages and as borrowed/transferred facades for the retained
ClipSelection child. Rust footnote and lookup owners hold their single reader
Page directly. The cache-only ProgressMapper Section and dictionary Chapter
adapter remain in `lib/Epub/`. See [Reader Page ownership](rust.md#reader-page-ownership).
Ordinary Home, Library, Sleep and sync consumers retain native Epub ownership.
Both routes use the streaming Rust core. The KOReader XPath adapter uses `xp_sync_xpath_*`;
Rust owns the parser and XPath state and consumes XML events directly. The pinned SDK's
OPDS, OpenSearch and XML catalog consumers retain their interfaces through the
small Expat API adapter in `lib/expat`; the firmware does not link Expat's C
parser. The original parser lives in `test/vendor/expat` as a host oracle.
See [Rust integration](rust.md#sdk-xml-compatibility) for the supported API and
allocation ownership.

```mermaid
flowchart LR
    A[Select book] --> B[Rust application]
    B --> C{Format}
    C -->|EPUB / TXT / Markdown| F[EpubSession]
    F --> D[Rust ReaderBook / native physical leaves]
    C -->|XTC / XTCH| E[Rust XTC session]
    D --> G[Parse OPF/TOC and collect CSS refs]
    G --> H[Build/load book.bin and css_rules.cache]
    H --> I[Section layout over the Rust ReaderBook]
    I --> J[Write section cache]
    J --> K[Render current page in Rust with native drawing resources]
```

Why caching matters:

- RAM is limited on ESP32-C3, so expensive parsed/layout data is persisted to SD
- repeat opens/page navigation can reuse cached data instead of full reparsing

Rust-owned UI scenes paint directly in Rust after borrowing the active target
and clear/text services. Native-origin UI screens enter the same renderer through
`xp_ui_render`. SDK component/measurement services remain native; this scene path
is separate from the EPUB page path, whose status bar is composed in Rust from
the one-way `status_facts` leaf. The native status painter remains for XTC and
the settings preview. Loading popups and progress are also composed in Rust from
a one-way theme snapshot; the existing refresh service submits the result.

## Reader internals call graph

This diagram zooms into the EPUB path to show the main control and data flow from activity entry to on-screen draw.

```mermaid
flowchart TD
    A[Rust application Reader launch] --> B{File type}
    B -->|Reflowable| C[EpubSession creates Rust ReaderBook]
    B -->|XTC / XTCH| Z[Rust XTC session]

    C --> D[ReaderBook load]
    D --> E[Locate container and OPF]
    E --> F[Build or load book.bin in Rust]
    F --> G[Load TOC and spine]
    G --> H[Load CSS cache or parse manifest/base-dir CSS]

    H --> I[Bind the image extractor to the ReaderBook]
    I --> J{Section cache exists for current settings?}
    J -->|Yes| K[Read section bin from SD cache]
    J -->|No| L[Parse chapter HTML and layout text]
    L --> M[Apply typography settings and hyphenation]
    M --> N[Write section cache bin]

    K --> O[Build page model]
    N --> O
    O --> P[GfxRenderer draw calls]
    P --> Q[HAL display band transfer]
    Q --> R[E-ink refresh policy]

    S[SETTINGS singleton] -. influences .-> J
    S -. influences .-> M
    T[APP_STATE singleton] -. persists .-> U[Reading progress and resume context]
    U -. used by .-> I
```

Notes:

- CSS files are collected from the OPF manifest and, when needed, discovered by
  streaming ZIP paths under the OPF content base directory; the firmware avoids
  preloading the full ZIP central directory for large books. The reader rejects
  incomplete discovery before parsing or saving CSS; the retained native Epub path
  for non-reader consumers keeps its inherited failure behavior.
- "section cache exists" depends on cache-busting parameters such as font,
  viewport size, paragraph alignment, hyphenation, embedded CSS, image rendering,
  and Focus Reading settings
- rendering favors reusing precomputed layout data to keep page turns responsive on constrained hardware
- progress/session state is persisted so the reader can reopen at the last position after reboot/sleep

## State and persistence

Two singletons are central:

- `src/CrossPointSettings.h` (`SETTINGS`): user preferences and behavior flags
- `src/CrossPointState.h` (`APP_STATE`): runtime/session state such as current book and sleep context

Typical persisted areas on SD:

```text
/.crosspoint/
  epub_<hash>_<size>_<mtime>/
    book.bin
    css_rules.cache
    progress.bin
    cover.bmp
    sections/*.bin
    img_* cache files
  settings.json
  state.json
```

`sections/*.bin` contains rendered pages plus anchor, paragraph, list-item, and
page-start visible-text-offset lookup tables. The offset table makes reading
positions content-based: KOReader XPaths resolve to an exact chapter offset,
and the current layout derives the corresponding page. For binary cache
formats, see `docs/file-formats.md`.

## Networking architecture

File Transfer and Calibre use separate activity owners in
`rust/crates/xp-ffi/src/app/transfer.rs`. Both run the server in
`rust/crates/xp-ffi/src/web/server`. Its HTTP and WebSocket transport in
`rust/crates/xp-core/src/web_wire` works through a socket trait. The adapter in
`rust/crates/xp-ffi/src/web/lwip.rs` binds it to the device sockets.

Modes:

- STA: join existing Wi-Fi network
- AP: create hotspot
- Calibre Wireless: STA flow specialized for Calibre plugin uploads

Server behavior:

- HTTP server on port 80
- WebSocket upload server on port 81
- WebDAV handler on the HTTP server
- UDP discovery listener for upload clients
- file operations backed by SD storage
- browser APIs for file management, settings, fonts, OPDS servers, and saved Wi-Fi networks
- activity requests faster loop responsiveness while server is running

Endpoint reference: `docs/webserver-endpoints.md`.

## Build-time generated assets

Some sources are generated and should not be edited manually.

- `scripts/build_html.py` generates `src/network/html/**/*.generated.h` from the HTML, JS, CSS, and SVG
  files under `src/` (today only `src/network/html/`). It minifies JS and CSS with the vendored rjsmin and rcssmin
  (`scripts/vendor/`), except pre-minified `*.min.js` files. The build stops on JS that rjsmin
  would corrupt: a template literal nested inside another one's `${...}`, or a regex literal
  after a character rjsmin does not expect, such as `x => /re/` (write `x => (/re/)`).
- The [translation generator](../../.agents/rules/generated-files-cache.md#translation-workflow) writes C++ headers and Rust string tables.
- `scripts/generate_hyphenation_trie.py` validates and copies raw hyphenation
  `.bin` files into `rust/crates/xp-layout/data/hyph/`. Refresh them explicitly with
  `./scripts/update_hyphenation.sh`; normal firmware builds embed the checked-in
  files. See the [trie format and refresh workflow](../hyphenation-trie-format.md).

When editing related source assets, regenerate via normal build steps/scripts.

## Key directories

- `src/`: app orchestration, settings/state, and activity implementations
- `src/network/`: web server and OTA/update networking
- `src/components/`: theming and shared UI components
- `lib/hal/`: hardware abstraction wrappers around freeink-sdk
- `lib/Epub/`: EPUB parser, layout, CSS handling, and hyphenation
- `lib/`: supporting libraries (fonts, text, filesystem helpers, etc.)
- `freeink-sdk/`: hardware SDK submodule (display, input, storage, battery). Docs: https://freeink.org/docs
- `docs/`: user and technical documentation

## Embedded constraints that shape design

- constrained RAM drives SD-first caching and careful allocations
- e-ink refresh cost drives render/update batching choices
- main loop responsiveness matters for input, power handling, and watchdog safety
- background/network flows must cooperate with sleep and loop timing logic

## Scope guardrails

Before implementing larger ideas, check:

- [SCOPE.md](../../SCOPE.md)
- [GOVERNANCE.md](../../GOVERNANCE.md)
