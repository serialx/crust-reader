# Updating the reader and going back

The X3 and X4 share the `x4` application. Use the SD firmware picker for a
local application `.bin`, including an older release. A download starts
from a newer release offered for this board. Use an application image on
its own. A full-chip image would include a bootloader and [saved
data](flash-inventory.md). The esp-hal firmware is still in development.
The test images below have no reader interface.

## One writer for the card and a download

1. The platform opens [ReaderFlash](../flash/src/c3.rs) with the chip flash
   and a temporary partition table buffer. The MMU identifies the running
   slot. The adapter checks the installed offsets, lengths and flags.
2. For the card, call [validate](../flash/src/update/mod.rs) before asking
   the reader to confirm. Reopen the file after confirmation. For either
   source, give `install` an `embedded_io_async::Read` that ends at the
   advertised image length, the length in bytes, one 4096-byte buffer and a
   cumulative progress callback. A network adapter must end at the end of
   the response body even when the connection stays open. Hold exclusive
   access to the driver until the future returns.
3. [The parser](../flash/src/update/image.rs) checks 65,536 to 6,553,600
   bytes, the ESP magic, C3 chip ID and revision, 1–16 segments, word
   alignment and bounds, the board tag, XOR checksum, padding length,
   optional appended SHA-256 and exact end of stream. Like the product, it
   accepts untagged images and rejects a different complete board tag.
   An X3/X4 image uses `CROSSPOINT-BOARD-V1:x4;`. The digest checks integrity.
   A download still needs the existing release and transport checks.
4. The writer erases sectors as needed in the inactive slot, reads back
   each write and leaves the first word erased until all checks pass.
   An error or cancellation before the final commit leaves the running
   selector in place. A partial install can overwrite the previous
   contents of the inactive slot.
5. After success, restart. Call `confirm` **after startup succeeds**.
   The reader requires successful board and clock settings reads, a card
   mount and a first return from the application loop.
   The installed bootloader changes new to pending on the first boot.
   A restart with that state still pending marks it aborted and selects
   the previous usable image. The writer refuses another install while
   the current image is unconfirmed. A confirmed image stays selected.
   To return later, install the earlier application from the card.

The C3 Arduino libraries' `sdkconfig:631–632` enables rollback and leaves
anti-rollback off. ESP-IDF `bootloader_support/src/bootloader_utility.c:396–405,444–452`
implements these transitions. Arduino usually confirms earlier, in
`cores/esp32/esp32-hal-misc.c:315–329`. The adapter uses
`esp-bootloader-esp-idf` 0.7.0 to identify the running partition and access
regions. Its `src/ota.rs:274–303` compares sequences alone. The new
selector also checks CRC and excludes invalid and aborted states as in
`rust/crates/xp-ffi/src/ota.rs:304–365`.

Product paths for comparison are `src/activities/settings/UpdateStorage.cpp:12–46`,
`rust/crates/xp-ffi/src/app/updates/flow.rs:85–141`,
`rust/crates/xp-ffi/src/web_jobs/flash.rs:76–196` and
`src/network/FirmwareFlasher.cpp:107–130` for the card. Downloads use
`rust/crates/xp-ffi/src/ota.rs:172–262` and
`src/network/OtaUpdater.cpp:33–44`. ESP-IDF does the final verification
there. The release lookup and the storage and HTTP readers are outside
this writer.

The [C3 board](../firmware/board/src/lib.rs) owns the driver. In a card or
download task, get the port with `crust_board::c3::FLASH.try_get()`. Treat
`None` as a layout or initialization failure. For a port named `port`, use
`let mut device = port.lock().await;` and
`crust_flash::update::install(&mut *device, source, size, buffer, progress).await`.
Drop the guard before requesting a restart. The hardware task can still
serve SD reads. Other settings requests fail while the port is busy.
The source callbacks in the development build stay unavailable until the
file and network services supply their readers.

## Reproducing the checks

On the prepared Mac, use Rust 1.101.0 and the offline crate cache.
Run from the checkout root with the existing release build lock.

```sh
export CARGO_HOME="$HOME/pio-slots/slot-embassy/cargo"
export CARGO_BUILD_JOBS=3
(cd flash && cargo test --locked --offline --all-features)
python3.13 /tmp/crust/prep58m/lock.py python3.13 flash/probe.py
```

The last command produces `flash/target/probe.bin`. **Use only synthetic
emulator flash** for this image. It changes the board diagnostic and the
clock floor and deliberately leaves the new selector pending. For a return
test set `FLASH_PRODUCT_BIN` to the absolute path of the original application
and add `--features round-trip`. The probe then confirms, rejects a damaged
stream and writes the original image back. Reset after `FLASH passed`.
The same input can run the host case with
`(cd flash && cargo test --offline --locked published_return -- --ignored)`.

For partition interoperability, run `python3.13 flash/tests/idf.py` with
the path to IDF's `components/nvs_flash`. Use `--generator PATH` for a
standalone Espressif `nvs_partition_gen.py` if the installed version wraps
a separate Python package. It also runs the ignored `idf_interchange`
test, with generated data and IDF's legacy blob fixture.

The separate `reader-test` feature reads real settings without printing or
changing them. It requires the second slot. The `--sector` fixture is
destructive and requires the first slot. It restores the last dump sector
and removes its temporary NVS key and namespace. Both are for supervised
test sessions with an in-memory backup and verified restoration only.
