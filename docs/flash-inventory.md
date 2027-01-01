# Flash inventory for X3 and X4

Scope is the installed C3 layout, the 2.1.0-crust.11 image and the default
step 81 build. Sizes and offsets below are in bytes. Multi-byte fields are
little endian. The [partition table](../partitions.csv) stays on the reader.
See [updates and return](flash-updates.md) for installation and startup.

| Area | Start | Size | Owner and esp-hal access |
| --- | ---: | ---: | --- |
| Bootloader | `0` | up to `0x8000` | ROM boots the installed ESP-IDF second stage. Leave it in place. |
| Partition table | `0x8000` | one `0x1000` sector | Read and check the entries with `esp-bootloader-esp-idf`. Never rewrite it. |
| `nvs` | `0x9000` | `0x5000` | ESP-IDF NVS, unencrypted. Read and write only the settings listed below. |
| `otadata` | `0xe000` | `0x2000` | Bootloader and both updaters read and write two selectors. |
| `app0`, `app1` | `0x10000`, `0x650000` | `0x640000` each | Run one, install only into the other. |
| `spiffs` | `0xc90000` | `0x360000` | Raw font cache. Leave it in place. |
| `coredump` | `0xff0000` | `0x10000` | ESP-IDF panic dump. Leave it in place. |

## Settings in NVS

The names in this table are the actual bytes before the NUL. A blob size
counts payload only. [Settings](../flash/src/settings.rs) is the typed API.
Read/write describes what the service can do. A read never provisions a
setting. Only a caller that has fresh random bytes can provision a missing
device secret.

| Namespace | Key | Type and bytes | Writer and reader in the product | esp-hal |
| --- | --- | --- | --- | --- |
| `devid` | `secret` | blob 32 | `lib/DeviceSecret/DeviceSecret.cpp:17–33` and `rust/crates/xp-ffi/src/hal/secret.rs:16–31` create once, then read for `lib/Epub/BookKey.cpp:72,81` | Read, provision once. Return errors for bad length or failed reads. |
| `cptime` | `floor` | i64 8, Unix seconds | `lib/TrustedTime/TrustedTime.cpp:18–59,73–80` uses Arduino Preferences at startup and time sync | Read, raise only. Keep the existing policy for how often to save. |
| `cphw` | `dev_det` | u8 1, 0 unknown, 1 X4, 2 X3 | `lib/hal/HalGPIO.cpp:27–63` reads the cached detection and writes it through Preferences | Read/write |
| `cphw` | `dev_ovr` | u8 1, 0 auto, 1 X4, 2 X3 | Same reader, external override. No product writer in that path. | Read only |
| `hw_calib` | `screenType` | u8 1 | OEM value, SDK `XteinkDetect/src/XteinkDetect.cpp:389–406,444–457` reads it for diagnostics | Read only. The emulator fixture sets a synthetic value. |
| `a4_hardware` | `power_profile` | u8 1 | Board provisioning, SDK `SDCardManager/src/SDCardManager.cpp:32–36` reads it on A4 | Read only |
| `freeink_epd` | `vcom_hist` | blob 4, count then three readings, newest first | SDK `FreeInkDisplay/src/driver/UcVcom.cpp:20–43,80–121` reads and saves history | Read/write. Wrong size or count above three means empty history. |
| `freeink_epd` | `vcom_prev` | u32 4, same four bytes | Same driver saves the old history before replacing the blob, removes it after commit | Read first if present. Keep the backup until the new history commits. Invalid backup blocks saving. |
| `crust-ble` | `bonds-v1` | blob 361, count then four 90-byte slots | The Arduino product does not use this namespace. | The [keyboard host](../firmware/bluetooth/src/bonds.rs) reads, replaces and forgets bonds through Settings. |
| `freeink-hid` | `n`, `b` | u8 1 and blob `51 × n`, up to four records | SDK `BleKeyboardHost/src/BleKeyboardHost.cpp:1652–1675` via Preferences. Each has 18 address bytes, 32 name bytes, 1 type byte (`include/BleKeyboardHost.h:104–114`). Zero count can leave the old blob. | Leave both. Pair again on the new host. |
| `phy` | `cal_version`, `cal_mac`, `cal_data` | u32 4, blob 6, blob 1904 | IDF `esp_phy/src/phy_init.c:731–734,804–875,947–971` loads calibration and stores it after full calibration. C3 size in `esp_phy_init.h:47`. | Leave all three. |
| `nimble_bond` | `our_sec_N`, `peer_sec_N` | blob 88 each | NimBLE bond store, local and peer records | Leave |
| `nimble_bond` | `cccd_sec_N`, `csfc_sec_N` | blob 16, blob 8 | Same store, client configuration and supported features | Leave |
| `nimble_bond` | `local_irk_N`, `rpa_rec_N` | blob 23, blob 14 | Same store, identity and address records | Leave |
| Other namespaces and keys | Any | Original type, size and bytes | Previous firmware or vendor | Retain, including when reclaiming a page. |

`N` is a decimal index starting at one. NimBLE-Arduino 2.5.1
`nimble/nimble/host/store/config/src/ble_store_nvs.c:39–84,110–127,233,354–360,405–426`
selects the keys and stores native records. Sizes are from the C3 default
ELF types and `ble_store_nvs_write`. The optional `ead_sec` and `p_dev_rec`
records are absent from this build. New pairings belong to the new host.
The reader's list of Wi-Fi networks and service settings on the card stays
separate from any driver records below.

### Wi-Fi driver

The IDF Wi-Fi library reads and writes `nvs.net80211`. Leave **all** of it,
including keys for modes the reader does not use. Arduino
`libraries/WiFi/src/WiFiGeneric.cpp:277–299,383,485,609` controls persistence.
The product requests RAM storage (`src/main.cpp:369` and
`src/activities/network/WifiSelectionPhysical.cpp:44`). Existing driver
records can still be present. The library also opens `misc` in
`misc_nvs_load`. No additional C3 key was identified there.

This is the driver descriptor table, not a dump of one reader. In the step 81
default ELF, `wifi_nvs_cfg_init` at `0x4213ef4a–0x4213fa7a` calls
`wifi_nvs_cfg_item_init` with the key, index, type and size in `a0–a3`.
`wifi_nvs_set` at `0x4213faf0–0x4213fc60` calls the adapter in
`esp_wifi/include/esp_private/wifi_os_adapter.h:101–111`. Both string buffers
and binary buffers use the blob setter. `ap.bssmaxidle` uses the u16 setter
despite a descriptor length of one.

| Type and bytes | Keys in `nvs.net80211` |
| --- | --- |
| u8 1 | `opmode`, `auto.conn`, `bssid.set`, `lorate`, `band_mode`, `nan.phym` |
| u8 1 | `sta.authmode`, `sta.chan`, `sta.phym`, `sta.phybw`, `sta.scan_method`, `sta.sort_method`, `sta.minauth`, `sta.pmf_e`, `sta.pmf_r`, `sta.btm_e`, `sta.rrm_e`, `sta.mbo_e` |
| u8 1 | `sta.phym5g`, `sta.phybw5g`, `sta.lowrate`, `sta.rssi_5g_adj`, `sta.ft`, `sta.owe`, `sta.trans_d`, `sta.sae_h2e`, `sta.sae_pk_mode`, `sta.bss_retry`, `sta.pwr_reset` |
| u8 1 | `sta.he_dcm`, `sta.he_dcm_c_tx`, `sta.he_dcm_c_rx`, `sta.he_mcs9_d`, `sta.he_su_b_d`, `sta.he_su_b_f_d`, `sta.he_mu_b_f_d`, `sta.he_cqi_f_d`, `sta.vht_su_b_d`, `sta.vht_mu_b_d`, `sta.vht_mcs8_e` |
| u8 1 | `ap.chan`, `ap.authmode`, `ap.hidden`, `ap.max.conn`, `ap.phym`, `ap.phybw`, `ap.sndchan`, `ap.pmf_e`, `ap.pmf_r`, `ap.p_cipher`, `ap.phym5g`, `ap.phybw5g` |
| u8 1 | `ap.chan5g`, `ap.sndchan5g`, `ap.chanisset`, `ap.chan5gisset`, `ap.csa_count`, `ap.dtim_period`, `ap.trans_d`, `ap.pro_keep_a`, `ap.lowrate`, `ap.ftm_r`, `ap.sae_h2e`, `ap.sae_ext` |
| i8 1 | `sta.minrssi` |
| u16 2 | `sta.lis_intval`, `bcn.interval`, `ap.bssmaxidle`, `ap.gtk_rekey`, `sta.ina_time`, `ap.ina_time` |
| blob 2, 6, 12 respectively | `sta.apsw`, `sta.bssid`, `country` |
| blob 32 each | `sta.pmk`, `ap.pmk`, `sta.sae_h2e_id` |
| blob 36 each | `sta.ssid`, `ap.ssid` |
| blob 65 each | `sta.pswd`, `ap.passwd` |
| blob 44, 132, 700 respectively | `sta.owe_data`, `ap.pmk_info`, `sta.apinfo` |

## Encoding and power loss

The five NVS sectors each have a 32-byte page header (state, sequence,
version, padding and CRC), 32 bytes of two-bit row states, then 126 rows of
32 bytes. An erased sector is all ones. The other IDF states are active,
full, freeing and corrupt. Each row goes from empty (`11`) to written
(`10`) to erased (`00`). `01` is illegal. See IDF
`nvs_flash/private_include/nvs_constants.h:35–69` and
`nvs_flash/src/nvs_types.hpp:40–75`. [The codec](../flash/src/format.rs)
uses IDF CRC32 over header bytes 4–27, or item bytes 0–3 and 8–31. Variable
payloads have a separate CRC over the exact data length.

A namespace is a u8 item in namespace zero. Each item names its namespace,
type, span and chunk in four bytes, followed by CRC32, key[16] and value[8].
Values include signed and unsigned 1, 2, 4 and 8-byte integers, strings
including the NUL, legacy blobs, and chunked blobs. A blob index contains
length (u32), chunk count (u8), first chunk (0 or 128) and two reserved
bytes. [The store](../flash/src/nvs.rs) appends before retiring the old
entry. The index publishes all chunks together. Opening resolves incomplete
rows, duplicate keys and orphaned chunks. One spare page permits recovery
from a reset while copying live rows out of a freeing page. See IDF
`nvs_flash/src/nvs_pagemanager.cpp:54–160`. A full store returns an error.
Never auto-format NVS. In particular the Arduino recovery path can erase a
store without a spare page (`cores/esp32/esp32-hal-misc.c:331–339`).

IDF `nvs_flash/src/nvs_page.cpp:734–746` looks for duplicates of the last
item on an active page. It can mistake a chunk of the older, committed
blob for a duplicate of a replacement chunk before the new index exists.
The writer marks a following row erased in the same bitmap word that
publishes the replacement. This keeps the chunk out of that last position.
Page collection can reclaim the erased row after the replacement commits.

## Selectors, cache and crash records

- `otadata` holds one 32-byte record at relative offsets `0` and `0x1000`.
  Each is sequence (u32), 20 reserved label bytes, state (u32) and CRC32
  of the sequence alone. States are new (0), pending verification (1),
  valid (2), invalid (3), aborted (4) and undefined (all ones).
  The highest usable sequence selects `(sequence - 1) % 2`. See
  `rust/crates/xp-ffi/src/ota.rs:304–365` and
  [the new selector](../flash/src/update/mod.rs).
- `spiffs` has eight 16-byte directory entries at `16 × i` in its first
  sector. Each contains `CPF2`, content key (FNV-1a with the low bit set),
  length and write sequence, all u32. Layout font data occupies up to
  131,072 bytes at `(i + 1) × 131072` for `i = 0…7`.
  `lib/EpdFont/FlashBlobCache.cpp:67–85,117–155,171–227` verifies the content
  on each mapping and can refill from the source. This is an optional raw
  cache. Do not mount or format the partition as a filesystem. The new
  adapter has no cache region, so returning to the product preserves it.
- The IDF panic handler can use the entire `coredump` partition. Its
  20-byte header at offset zero has five u32 fields for total length,
  version, task count, TCB size and memory segment count. The ELF data and
  padding end with a four-byte CRC32. See C3 `sdkconfig:2199–2213`,
  `espcoredump/include_core_dump/esp_core_dump_types.h:143–147` and
  `espcoredump/src/core_dump_flash.c:202–239,256–302,316–365`.
  The product checks it at boot. No sector is reserved for another format.
  Keep the new panic record in separate retained RAM with its own marker.
  Avoid the product's `0x50414e49` RTC marker and do not overwrite its
  `/crash_report.txt` on the card (`lib/hal/HalSystem.cpp:24–31,120–128`).
  Only the dedicated sector test temporarily changes the last sector and
  checks the restored bytes before it reports success.

## Identity

The six-byte factory base address is in eFuse. Service identity must use
the base or station address, even when serving an access point. The product
uses these bytes in `src/sync/SyncEngine.cpp:48`,
`lib/Serialization/ObfuscationUtils.cpp:19`, `lib/hal/HalSystem.cpp:140`,
`src/activities/network/WifiSelectionPhysical.cpp:31,51` and
`src/activities/settings/AboutHardware.cpp:37`. Use
[station_address](../flash/src/c3.rs) without an address override.

| Interface | ESP-IDF on this C3 | esp-hal 1.3.0 default |
| --- | --- | --- |
| Station | Base | Base |
| Access point | Base plus one in the last byte | Locally derived from base |
| Bluetooth | Base plus two in the last byte | Locally derived from base, last byte plus one |

These are the derivations in the C3 `sdkconfig:1856–1862`,
`esp_hw_support/mac_addr.c:16–20,368–401` and esp-hal
`src/efuse/mod.rs:278–301`. Neither the access point nor Bluetooth address
replaces the stored device secret. Return to the product to use its old
Bluetooth records with its old address.
