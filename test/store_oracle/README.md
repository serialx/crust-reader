# Store byte oracle for STORE1

The candidate build takes tracked files from the worktree, including local edits.
Stage new files first. It uses JOIN3 board probes and RecentPhysical, with the
same generated profiles and card as the reference.

The reference is `fd624d61dc3694c5e9004650f9540a8cfacf8c9a`. Keep that Git
object available. [build.py](build.py) exports its C++ **and** Rust into a
temporary directory. A checkout after STORE1 can therefore still build the
old side without keeping a second product tree in Git. The only adaptations
are the font-size test header used by `test/settings_store/run.py:171` and
[three host exports](exports.rs) for otherwise internal Rust calls.
The SDK methods are compiled from the checked pin with an in-memory volume.
The board, String, NVS, MAC and random source are host fixtures. Use only
generated inputs. Output includes decoded fixture bytes.

## Run from the repository root

Use a POSIX host, Python 3 with lzma, C++20, the repository Rust toolchain
and the pinned SDK. Fetch the public Base64 dependency once into the ignored
build directory. The build checks both dependency commits and uses at most
four Cargo jobs.

```sh
git submodule update --init freeink-sdk
git clone --depth 1 --branch mbedtls-3.6.4 https://github.com/Mbed-TLS/mbedtls.git build/store_oracle/mbedtls
python3 test/store_oracle/build.py
python3 test/store_oracle/test_oracle.py -v
python3 test/store_oracle/run.py
```

The last command regenerates the commands and compares all 37,754 results
with [golden.xz](golden.xz). Its first line is the lowercase SHA-256 of
the complete command file, then the unmodified stdout of the pinned program.
The capture used arm64 macOS, libc++ and mbedTLS `c765c831e5c2`. Host
`std::string` capacity, allocator calls and word size can differ elsewhere.
For a different ABI use the two-program comparison on the same host.
Do not refresh the golden from a candidate.

```sh
python3 test/store_oracle/run.py --generate build/store_oracle/commands
python3 test/store_oracle/build.py --candidate
python3 test/store_oracle/run.py --commands build/store_oracle/commands --candidate build/store_oracle/candidate --repair
```

The live driver links the current stores. [legacy.rs](legacy.rs) and
[repair.rs](repair.rs) implement the shared host probe. The candidate also
accepts `ensure` for testing lazy identity loading before enrollment.
When the command digest matches the captured ABI, `--repair` first checks
every reference record against the original golden. Without `--repair`, comparison
requires the exact old results. With it, the exact pre-v2 sync migration notice omits the destination.
The reference and golden remain unchanged. [repair.json](repair.json) specifies
only the three command lines (SHA-256 including LF) for refused LCP identity,
OPDS password and OPDS header decodes. In the arm64 corpus these are 14768,
16285 and 16286. Each pair expects `memory`, then a rejected save without I/O.
`{input}` stands for the original file bytes from that command. A successful
retry releases the write block. The failed upgrade save on 16277 keeps its
old result. The immutable reference and golden still reproduce the loss.

[run.py](run.py)
checks every byte, including record count and order. It reports the input
line, operation and first differing output offset without printing the data.
[test_oracle.py](test_oracle.py) changes a byte, exchanges the two write
events of a pair, drops the automatic save and flips a refused allocation's
return value. Each must fail at the affected line.

## Command file

Each ASCII line starts a clean process with boot defaults. Within a line
state and files survive from one operation to the next. For example, these
lines load an empty JSON object and save again, then try a failed replacement
of a different file.

```text
keys settings 7b7d - load save
keys ko 7b7d - load@rename2 save
```

The columns are board, store, initial main file, initial backup, then one or
more operations. Use lowercase hex for raw bytes, `-` for absent and `_` for
an empty main file. `keys` and `touch` combine optional settings with physical
buttons or touch and Home. `plugin` adds a synthetic plugin marker to
`keys` (Oracle.cpp:44–69,319–333).

- `load` and `save` call the store. `owner` saves settings, state or KOReader
  from Rust. `pair` calls KOReader then settings, following the two writes in
  `test/settings_store/Save.cpp:152–158`. `get` reads the NVS secret.
- `put` and `erase` mutate the fixture entry. OPDS uses add and index zero,
  with `update` for replacement. KOReader only supports erase. `reload` uses
  the OPDS visit. `browser-put`, `browser-update` and `browser-erase` use
  the Rust visit or browser callbacks. For passphrases the browser receives
  an empty value on erase, outside its normal nonempty contract.
  `browser-get` reads tokens or a passphrase. The fixed arguments and
  dispatch are in `Oracle.cpp:192–283`.
- Append one fault after `@`. Card faults are `openr read mkdir openw short
  full sync close rename1 rename2 rollback remove`. NVS uses `open read set
  commit`. `lock` probes the mutex on the first read, write and each rename.
  See `HalStorage.h:20–116`, `nvs.h:5–36` and `Oracle.cpp:164–190`.
- `--counts` on the reference prints three counts per operation.
  [corpus.py](corpus.py) enumerates every zero-based refusal point for
  populated loads, saves, migrations and mutation paths in `sweeps()`.
  `strN` refuses a String construction from nonempty text, reserve or concat
  even if the host string has spare space. `rustN` refuses a single heap
  allocation or reallocation through `test/cmake/xp_ffi_host.cpp:48–60,85–107`.
  `cppN` stops at an infallible native new, reporting `fatal-new` and the
  current card without unwinding across C ABI calls. It ends that scenario.
  This is a host model of a terminal allocation failure. It does not measure
  a device reset. See `Arduino.h:7–39` and `Oracle.cpp:285–365`.
  The reference rejects an unreached refusal. Map refusal points explicitly
  when replacing an allocator so a missing operation cannot silently pass.

Each output line starts with `0`, `1`, `void`, the pair's two result bits
or `fatal-new`. Tab-separated records follow in this order (Oracle.cpp:100–162).

1. `io` with operation, path or rename paths, byte count, and `failed` on
   false. A failed exists means absent. `write/N` requests N bytes and the
   final count gives bytes accepted. The volume records the SDK's operations,
   above physical sectors.
2. `file` with path and hex contents for **every** remaining file in path
   order, including temporary files and backups. An empty hex field is zero
   bytes. Absence means no file.
3. `log` with each store diagnostic in hex, then `field` with the observed
   synthetic values in hex. A wrong MAC can change a decoded field while
   a later save reproduces the input bytes. The extra observations expose it.

## Shared persistence rules

Source lines below refer to the base. `F/` means `rust/crates/xp-ffi/src/`,
`S/` means `F/settings/`, and `SD` means
`freeink-sdk/libs/hardware/SDCardManager/src/SDCardManager.cpp` at
`91af3399f451dc582971cf36d05b59ba607b3a84`.

- The boot loads are in `src/main.cpp:972–997`. The stored JSON is compact.
  Wrong types use each query's fallback. An unknown key is absent in the next
  serialization. The last duplicate wins. Some old identity and display
  strings accept raw bytes at specific paths. String scratch refusal is a
  parse failure. Refusing the settings index falls back to scanning.
  See `S/wire.rs:69–119,146–216,248–321,350–418` and
  `F/saved_json.rs:104–162`.
- `PersistableStore` locks across serialization and the entire write.
  File load also locks, then releases before a requested save. **In-memory**
  snapshots such as `statusBarSpec()` stay unlocked. The probe runs readers on
  a second thread while the writer is stopped in the volume, checks that the
  mutex is unavailable and bounds a deadlock with an alarm. See
  `lib/Serialization/PersistableStore.h:16–32,64–84`,
  `lib/Serialization/PersistableStore.cpp:46–64`,
  `src/CrossPointSettings.cpp:53–67` and `test_oracle.py:65–79`.
  Wi-Fi has separate row and file locks (`S/wifi.rs:36–52,416–426`).
- Missing files return false before opening. Empty, failed or over-50,000-byte
  reads, malformed JSON or parser allocation failure return false before
  applying the document. The SDK appends 256-byte reads until a nonpositive
  result and ignores the concat result. A backup alone cannot pass the
  store's exists check even though the SDK can read a backup.
  See `lib/hal/HalStorage.cpp:139,194–196,264`, SD 418–456 and 649–662,
  `F/settings.rs:644–670`, `S/wifi.rs:448–480`, `S/recent.rs:179–204`,
  `S/opds.rs:163–200` and `S/browser.rs:346–379`.
- The directory request precedes finishing the document. Its result is
  ignored. Failed serialization, append or secret encoding prevents the
  file write. An automatic upgrade save failure logs an error and leaves
  the successful load result true. See `lib/Serialization/PersistableStore.cpp:23–40,65–87`,
  `F/settings.rs:644–670,691–705`, `S/wire.rs:246–251,284–290,445–449`,
  `S/wifi.rs:428–480` and `S/opds.rs:191–200`.
- SD 560–616 first restores any `.bak`, opens `.tmp` with truncation, prints,
  syncs and closes. A short or zero write, failed sync or failed close returns
  false and attempts temporary cleanup. Publication renames main to backup if
  present, then temporary to main, then removes backup. Rename or backup removal
  failure returns false. A second rename failure attempts rollback. Persistent
  rename failure can leave only the backup. Persistent remove failure can leave
  new main and old backup together. See also SD 672–679 and
  `test_oracle.py:65–79`.
- Every `_obf` value below uses repeating XOR with six MAC bytes and Base64.
  Writing uses 48-byte chunks. Empty text stays empty. Invalid or oversized
  input decodes to empty on the native path. Only Wi-Fi checks length and
  CRC. The test MAC is in `test/settings_store/stubs/esp_mac.h:3–7`.
  See `lib/Serialization/ObfuscationUtils.cpp:14–78`, `F/settings.rs:715–745`,
  `S/wifi.rs:239–272,351–413`, `S/browser.rs:98–153` and
  `lib/Serialization/CredentialIntegrity.h:14–20`.

## Files in /.crosspoint/

Only KOReader writes a version field. The lists give serialization order.
Each row inherits the shared failures above. Operations that change live rows
can leave those changes in memory on a failed save, as checked by
`test_live_mutation_survives_failed_save`.

### settings — settings.json

`src/CrossPointSettings.h:496`, `src/CrossPointSettings.cpp:33–51`,
`rust/crates/xp-ui/src/settings/table.rs:359–513`, `S/table.rs:81–122`
and `S/ble.rs:10–33` define this order. Brackets mark conditional keys.
The table filters rows by board. The text settings UI borrows fields from
this same record (`src/activities/settings/TextSettingsStorage.cpp:69–86,121–134`).

```text
sleepScreen sleepScreenCoverMode sleepScreenCoverFilter quickResumeSleepScreen
hideBatteryPercentage refreshFrequency uiTheme [fadingFix] [frontlightRestoreOnWake]
screenInverted fontFamily lineHeight wordSpacing characterSpacing screenMargin
paragraphAlignment embeddedStyle [publisherFonts] focusReadingEnabled hyphenationEnabled
orientation extraParagraphSpacing paragraphIndentSpaces textAntiAliasing imageRendering
readerMenuStyle vocabularyHistoryEnabled [vibration hapticIntensity] sideButtonLayout
[slideSwitchAction] [touchReaderControls pageTurnGesture previousPageGesture tapForReaderMenu]
[frontButtonFollowOrientation] sideButtonFollowOrientation longPressButtonBehavior
tiltPageTurn [backShortToFileBrowser] pluginsEnabled pluginHubPromptHidden sleepTimeoutMinutes
showHiddenFiles showFileExtensions libraryUseMetadata libraryRecentOpenedOnly
removeReadBooksFromRecents moveFinishedToReadFolder opdsDownloadFolder opdsFilenameFormat
frontlightBrightness [frontlightWarmth] frontlightOn statusBarChapterPageCount
statusBarBookProgressPercentage statusBarProgressBar statusBarProgressBarThickness
statusBarTitle statusBarBattery xtcStatusBarMode statusBarClock clockUtcOffsetQ
clockFormat clockTimezone clockDst clockShowHeader clockHasBeenSynced
[homeButtonTapAction homeButtonDoubleTapAction homeButtonLongPressAction]
frontButtonBack frontButtonConfirm frontButtonLeft frontButtonRight fontSize
[sdFontFamilyName] [uiFontFamilyName] [dictionaryName] longPressMenuFunction
shortPwrBtn doublePwrBtn language [keyboardLayouts] blePageTurnerEnabled blePick
blePeerAddr blePeerName blePrevKeyUsage bleNextKeyUsage [bleRemotes]
```

- Numeric ranges clamp, invalid choices keep their live values for table rows.
  Duplicate front roles reset the mapping. Names are bounded and empty optional
  names disappear. BLE remotes contain `addr binds` in that order, up to four
  remotes and eight valid bindings each. Missing BLE enable requests a rewrite.
  See `S/table.rs:39–42,124–145,288–305`, `F/settings.rs:752–766`,
  `F/ble.rs:8–23` and `S/ble.rs:36–70`.
- Missing plugin enable scans for installed plugins. Missing or invalid indent
  derives from paragraph spacing or clamps to 0–5. Combined touch modes 1–3
  split when both gestures are missing. Legacy `sleepTimeout` indices map to
  1, 5, 10, 15 or 30 minutes. Missing side orientation resets it to zero.
  These request rewrites (`S/table.rs:159–202`).
- `doubleClickPwrLight` supplies a fallback without requesting a rewrite by
  itself. Font sizes 0–3 become 12, 14, 16 or 18. Home can inherit the long
  press menu action. Family 0 or 2 can supply NotoSerif or OpenDyslexic
  when the SD name is empty. A family other than 1 requests a rewrite.
  Legacy `lineSpacing` becomes `lineHeight` when absent. See
  `S/table.rs:204–285`. Rust owner saves return success (`S/save.rs:15–38`).

### state — state.json

`openEpubPath sleepLcgCount sleepLcgState sleepOverlayLcgCount sleepOverlayLcgState
readerActivityLoadCount lastSleepFromReader showBootScreen`. Old sleep rings
are ignored. Missing cycle words become zero, with no automatic save.
The Rust sleep save only logs failure. See `src/CrossPointState.h:22`,
`src/CrossPointState.cpp:21–42`, `F/settings.rs:583–634`, `S/save.rs:52–78`.

### recent — recent.json

`books[]` contains `path title author coverBmpPath`. First ten rows, no
automatic upgrade save. Invalid display text is repaired. Failed allocation
during parsing keeps the previous rows. Removal returns true for a found
path even if saving fails. See `src/RecentBooksStore.h:12–14`,
`F/settings.rs:455–467`, `S/recent.rs:9–10,65–82,120–151,163–204,222–260`.

### ko — koreader.json

`cfgVersion username password_obf serverUrl serverType matchMethod sendMetadata
syncClippings syncOnSleep syncBehavior headers`. Two header rows have
`name value_obf`. Saves version 3. Missing or invalid version defaults to 1.
Before 2, a populated account with empty URL pins the old KOReader endpoint.
Before 3 or with missing type, normalized URL selects server type. These cases,
out-of-range server type, missing or out-of-range sync behavior and nonempty
fallback `password` request a save. Invalid match method resets to zero without
itself requesting a save. A newer valid version does not force a rewrite.
Header loading updates only supplied slots. The Rust editor save and native
clear return void. See `lib/KOReaderSync/KOReaderCredentialStore.h:66`,
`lib/KOReaderSync/KOReaderCredentialStore.cpp:81–146,177–182`,
`lib/Serialization/PersistableStore.cpp:88–109`,
`rust/crates/xp-core/src/sync/credentials.rs:4–17,30–58,68–145`,
`S/sync.rs:43–72,200–233` and `lib/KOReaderSync/KOReaderStorage.cpp:52–61`.

### wifi — wifi.json

`lastConnectedSsid credentials`. Each row has `ssid password_obf password_len
password_crc32`. Up to eight rows. Nonempty fallback `password`, missing length
or missing checksum requests a rewrite. Invalid or mismatched metadata or
passwords over 64 bytes drop that row and request a rewrite. A wrong MAC
with a matching-length password normally fails CRC. With no checksum a row
can be accepted and rewritten. Allocation failure building rows abandons the
new set. Adding at capacity or removing a missing row fails. See
`src/WifiCredentialStore.h:14`, `S/wifi.rs:14–15,96–112,170–191,239–349,386–414,448–480`.

### opds — opds.json

`servers[]` contains `name url username password_obf headers` with two
`name value_obf` rows. Eight servers. A nonempty fallback `password` requests
a save. Invalid indices and adding to a full store fail before saving.
A refused visit decode buffer can empty a field and still return success.
See `src/OpdsServerStore.h:44`, `src/OpdsServerStore.cpp:40–96`,
`F/settings.rs:433–451,455–467,480–519,540–566`,
`S/opds_device.rs:121–137` and `S/opds.rs:103–119,163–200,235–253`.

### tokens — opds_tokens.json

`tokens[]` contains `url access_obf refresh_obf refresh_url`. Empty URLs
are skipped. Each decoded token is limited to 2,048 bytes. Invalid tokens
become empty without a rewrite. Empty access on put removes the row, unchanged
values skip saving and a ninth insertion evicts the oldest. See
`src/OpdsTokenStore.h:41`, `src/OpdsTokenStore.cpp:29–66`,
`F/settings.rs:455–467,480–488,520–535,540–556,858–883`,
`S/browser.rs:236–260` and `src/OpdsBrowserStores.cpp:55–98`.

### lcp — lcp_passphrases.json

`passphrases[]` contains `provider key_obf`. Up to eight nonempty providers
with nonempty decoded values of **at most** 64 bytes. No hex validity or exact
length check, no automatic rewrite. Native empty puts delete, equal puts skip
saving and insertion at capacity evicts the oldest. The browser's nonempty
put path updates or inserts directly. See `src/LcpPassphraseStore.h:21–29`,
`src/LcpPassphraseStore.cpp:9–69`, `S/browser.rs:264–318`,
`src/OpdsBrowserStores.cpp:98–119`.

### device — lcp_device.json

`device_id priv_obf`. The Rust browser owns this identity. Missing, empty
and invalid JSON preserve the prior fields. A valid document can load with an
empty private field on decode failure, including over 64 bytes or a refused
allocation. Failure to reserve the ID returns false but still replaces the
private field. No rewrite. See `S/browser.rs:36–39,121–153,325–405`,
`F/settings.rs:715–745` and `test_refused_decode_still_reports_success`.

## secret — NVS, separate from card obfuscation

Namespace `devid`, key `secret`, exactly 32 bytes without a version. Only
a missing blob triggers generation, set and commit. A bad size or failed
open, read, set or commit returns false and allows retry. Success caches
the bytes. The test uses a deterministic counter and models visibility at
commit. See `lib/DeviceSecret/DeviceSecret.cpp:15–45`,
`F/hal/secret.rs:19–53` and `test_nvs_cache_and_retry`.

## Ordered gate for STORE2

After generating the full commands and building the candidate above, run

```sh
python3 test/store_oracle/test_ordered.py -v
python3 test/store_oracle/ordered.py
```

[ordered.py](ordered.py) checks both the original file records with the six
STORE1 exceptions and the complete event stream in one execution. It requires
the captured ABI. [ordered.xz](ordered.xz) was captured **before** any row
changed, from the tracked product files at `0c577835c`. Never update it from
a proposed replacement. The decompressed prefix is the same command SHA-256
line as golden.xz. The rest is the candidate's `--trace FILE` output for that
command file. Each command has a little-endian u32 count then that many
six-u32 events in execution order. Line and operation select the store and
fault, including all strN, rustN and cppN sweeps. The ordinary stdout stream
contains synthetic fields and file bytes. Keep it in the comparator only.

[Trace.h](Trace.h) defines the tags. String events record attempt, requested
bytes, capacities before and after, and success. Heap events record the domain
ordinal, bytes and a fork-local block number (zero on refused new or malloc).
Realloc preserves identity and records old size and success. Free identifies
the live block. Vector events bracket reserve and native pushes, including
no-growth requests. Field events mark JSON reads and writes with row,
subrow and schema name IDs. Row events mark native field accesses. UINT32_MAX
means no index or scratch. No value, heap address or full file path goes into
the event stream. SDK operations use name IDs and main/temp/backup classes.
Lock IDs 1–6 are store, recent, visit, NVS, Wi-Fi file and Wi-Fi rows.

[trace_hooks.py](trace_hooks.py) applies hooks only to the temporary live
sources. The fork records calls during execution, before observations.
The log and live-block array are fixed and overflow aborts. Native new failure
ends the fork at the request without unwinding. The instrumented heap is
the same host model as --counts, excluding observer and filesystem internals.
These events do not measure device allocator metadata or resets.
[test_ordered.py](test_ordered.py) checks every requested failure by ordinal,
the lock nesting, a swapped pair, a skipped reserve and broken framing.

## STORE4 startup and Home

After building the live driver, run `python3 test/store_oracle/test_joint.py -v`.
The six extra scenarios use a separate J5D pin (`49353873c`). Each record in
`joint.xz` contains the normal ordered event block, then the 32-byte SHA-256
of the complete result including logs and all files. No payloads are printed.
The original pins and STORE1 exceptions stay unchanged.

`joint.py` extracts the calls between KOReader and theme installation and the
two OPDS expressions in the Home snapshot and picker count. `Joint.h` runs
both passes in the same fork. It refuses the first Rust allocation of each load
in turn. It also covers a legacy rewrite, a refused visit decode and a rejected
write. During that write a second thread reads both Home facts while the
writer holds the file mutex. The test checks the retry and the subsequent save.
The negative controls exchange two load bodies and drop a vector reservation.

## STORE5 recent books and saved networks

Build the live driver above, then run `python3 -B test/store_oracle/test_rows.py -v`.
The [row scenarios](rows.py) and [reader probes](readers.rs) have a separate
[pin](rows.xz) from `980cb8c43`. Its format is the same as joint.xz. Capture
each block with `leaf_records.pack(data, result)` in `rows.capture()` order on that
parent only. The comparator keeps synthetic bytes in its private pipe. The
driver refuses these scenarios without the trace and pipe. The pin contains
numeric events and result digests. It carries no field contents.

- The fourth input column on these lines supplies a second main file.
  `replace` changes the volume while retaining the live rows. `chunk` returns
  at most 127 bytes per read. `cut` returns 127 bytes and then a read error.
  The tests compare the original rows after both a damaged file and a cut,
  then check the next good reload. They pin the first ten books, eight valid
  networks, 64-byte bound, length and CRC failures, legacy rewrite and
  failed rewrite. The reader command visits Home, Library, the clock flag,
  the saved list, credential lookup and both variants of the web row copy.
- [joint.py](joint.py) takes the actual order of the recent load, locale
  selection and next load from setup. A locale marker stands in for the
  hardware. [trace_hooks.py](trace_hooks.py) bypasses only the web fixture
  observer on these lines. This removes its extra row lock from save and
  mutation. The earlier traces keep their original configuration.
- Event 22 identifies the row and field just before the parser hands the
  borrowed text to the copy operation. Event 23 records reader positions,
  flags and lengths. Event 24 checks the visible count after each command,
  excluding the observer’s own lock. Every String, Rust and native allocation
  in the scenarios gets its own refusal run, including failing I/O paths.
  [The controls](test_rows.py) reverse the file and row locks, copy before
  reserve, drop a network on a cut, exchange survivors and reorder releases.

## Loader and credential codec boundaries

Run `python3 -B test/store_oracle/test_leaves.py -v` after building the live
side. This pin uses the firmware at `db3f1a4e2`.
[The instrumentation](leaves.py) runs in a disposable source tree. Extra
events are enabled only for `--leaves` with a private result pipe. The
[45 cases](test_leaves.py) use [the same block format](leaf_records.py) as joint.xz.
Keep [leaves.xz](leaves.xz) separate from the big command corpus.

- Events 25–29 mark document construction and destruction, static path IDs
  for reads and writes, parser scratch, input close and Rust decode resize.
  The tests distinguish refusal of the text buffer from refusal of the
  optional settings index. They check the first unlock precedes a migration
  save, including a failed rename, and check which file each save targets.
- Events 30–35 mark the MAC read and key width, Base64 encode, size query,
  decode and native post-resize. Event 17 precedes native resize even when
  capacity suffices. Hardware faults can be injected independently at query,
  decode and encode. The independent six-byte XOR expectation comes from
  `corpus.hidden`. No key bytes or text go in these events. Chunk checks
  cover both sides of 48 and 96 bytes. Negative controls include changing a
  key byte, omitting calls, replacing a failure code, saving under the lock,
  changing a write target and dropping a legacy rewrite.

### KOReader credential calls

On the same live binary run `python3 -B test/store_oracle/test_credential_calls.py`.
The [pin](credential_calls.xz) comes from `50acb5577`. On that revision, write
`pack(data, result)` to an XZ stream for each `(_, _, data, result)` from
`test_credential_calls.capture()` in order. It includes 3,607 operations with
1,940 individual refusals. Only events and result digests leave the private
comparison. Both keys are present at the chunk boundaries. The tests exchange
a valid result with its fallback and cover invalid input, an embedded zero,
failed query, failed decode and a refused migration encode.

## Reading state

The [state scenarios](test_state.py) use [state.xz](state.xz), captured on
the J5H joint store firmware at `973b47470` before moving the state record.
Run `python3 -B test/store_oracle/test_state.py -v` after building the candidate.
To reproduce the pin on that firmware with the test hooks present, write
`leaf_records.pack(data, result)` for each `(_, _, _, data, result)` from
`test_state.capture()` into one XZ stream. Only events and digests are stored.

- Board `state` requires a private result pipe. The observer reads the live
  path, both cycles, counter and flags after each command, outside the meter.
  `change` grows a synthetic path and sets all the words. `clear` checks
  capacity reuse. `reader` invokes the EPUB save. `owner` invokes the sleep
  save. Event 36 marks the closing JSON call even on append failure.
- The 55 scenarios include 4,641 refusal runs at the positions measured
  before the cut, including failures on already failing card operations.
  A refused native path allocation ends that fork. The controls exchange
  JSON finish and mkdir, skip a reserve and append a redundant save.
- State does not request migration. A settings migration supplies the positive
  control for unlocking before a failed resave while returning load success.
