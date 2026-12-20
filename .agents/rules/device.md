# Power, storage and services

Follow the [stop-and-ask cases](../../AGENTS.md#rules-that-always-apply) before changing
sleep, power or storage. Keep the [file contracts](generated-files-cache.md)
and [service interfaces](architecture-hal.md#service-and-plugin-contracts).

## Power and network use during sleep

Idle wait may restore CPU frequency when it detects a raw press. Keep the idle threshold,
reduced frequency and sleep timers unchanged.
See `rust/crates/xp-ffi/src/app/runtime_ports.rs:13`,
`rust/crates/xp-ffi/src/app/driver.rs:409`.

Keep sleep sync opt-in, allow an existing connection but block a new join below 20% known
charge, and never log network names. Try up to two networks for 10,000 ms each and allow
four plugin drain attempts within 15,000 ms without adding an overall deadline.
See `src/activities/reader/RustEpubResources.cpp:2242`, `src/main.cpp:398`,
`src/main.cpp:390`, `rust/crates/xp-ffi/src/settings/sleep_network.rs:132`, `rust/crates/xp-ffi/src/app/driver.rs:186`,
`rust/crates/xp-ffi/src/plugin/drain.rs:60`.

Exclude synchronous activity time from the idle timeout. Keep the 30,000 ms panel idle
threshold.
See `rust/crates/xp-ffi/src/app/driver.rs:186`,
`rust/crates/xp-ffi/src/app/driver.rs:368`.

## Sleep and wake

Reserve the plain built-in screen before the sleep message. If Quick Resume cannot draw,
use the plain dark screen and ordinary wake, removing stale or partial files even when the
fallback also fails.
See `rust/crates/xp-ui/src/boot/sleep.rs:275`,
`rust/crates/xp-ui/src/boot/sleep.rs:262`, `src/main.cpp:1120`.

Stream Quick Resume writes in bands. On X3 UC8253 and UC8279d only, allow one successful
52,272-byte wake allocation for both seed planes, release it before the next paint and use
ordinary wake if it fails.
See `rust/crates/xp-ui/src/boot/sleep.rs:70`, `src/main.cpp:309`,
`rust/crates/xp-display/src/tests.rs:546`.

On the C3 band path, a failed boot splash band paint calls the fatal boot handler. Do not
try to draw another status screen.
See `src/activities/boot_sleep/StartupResources.cpp:54`,
`rust/crates/xp-ffi/src/app/startup.rs:275`.

On the C3 X4, read the saved frame in chunks and retain the picture on the panel without
seeding controller memory.
See `src/main.cpp:338`.

## Storage, progress and sync

In the single directory pass retry the interrupted record once from its saved cursor only
on a latched SdFat read error.
See `rust/crates/xp-ffi/src/app/files/storage.rs:106`.

Log failed SD shutdown or USB mass-storage end and continue sleep or restart without
retries.
See `lib/hal/HalStorage.cpp:53`, `lib/hal/HalStorage.cpp:102`.

Keep both reading-progress writers in upstream order, removing the destination before
renaming the temporary file.
See `src/activities/reader/ProgressFile.h:22`,
`rust/crates/xp-ffi/src/app/epub/persistence.rs:75`.

Key EPUB caches by path, size and modification time. On first use move a legacy path-only
directory, dropping sections but preserving progress, and keep the old directory if the
book cannot be read or the move fails.
See `lib/Epub/Epub.cpp:54`, `lib/Epub/Epub.cpp:58`, `src/util/BookCacheUtils.cpp:17`,
`rust/crates/xp-ffi/src/app/epub/session_book.rs:85`.

Apply remote-ahead progress automatically in Smart mode including alternate hashes and
percentage-only matches. Keep upstream bookmark deletions after account changes and leave
history replay unchanged.
See `rust/crates/xp-ui/src/koreader/run.rs:121`, `rust/crates/xp-ui/src/koreader/run.rs:149`.

Honor WebDAV overwrite by deleting the requested destination and state without a journal
or backup and undo in-call failures in reverse. After interruption keep each store
readable at the old or new path without further deletion and let a repeated move finish or
refuse cleanly.
See `rust/crates/xp-ffi/src/web_jobs/dav.rs:415`,
`rust/crates/xp-ffi/src/web_jobs/dav.rs:445`,
`rust/crates/xp-ffi/src/app/clippings/paths.rs:350`.

## Networks and plugins

Keep driver scan order for Wi-Fi rows tied on saved status and signal strength.
See `rust/crates/xp-ui/src/network/wifi_resources/row.rs:116`,
`rust/crates/xp-ui/src/network/wifi_resources/tests.rs:254`.

Count the expanded URL, body and headers together before sending and limit them to 16,384
bytes. Reject oversized requests before transport, limit the retained XML base separately
to the same size and handle an oversized sidecar as a failed write after download without
delaying credential saves.
See `src/activities/plugins/PluginCatalogTemplate.h:13`,
`rust/crates/xp-ffi/src/plugin/catalog/template.rs:387`,
`rust/crates/xp-ffi/src/plugin/catalog/mod.rs:125`,
`rust/crates/xp-ffi/src/app/catalog/plugins/binding/install.rs:482`.
