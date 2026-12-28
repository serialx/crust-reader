# X3 cold boot, parent bfadf3b8b, ui_oracle

The input and result are independent. Seed a fresh card from `seed.z`, never
from the expected `settings.json`. The seed is the image staged by
test/ui_screens/capture.py for x3-o0-d0-boot, before launching the guest.
Inflate with zlib. Read a little-endian u64 image length, then records of
a little-endian u32 sector index and 512 bytes. All omitted sectors are zero.
The final card from the same run changed only /.crosspoint/settings.json.
The initial file was 274 bytes. The guest resaved 1,619 bytes.

`case.txt` comes from the public cold-start boundary arguments and returns.
Times are guest milliseconds, with the wake clock sampled in call order.
The first 1 ms RTOS delay ended in the same millisecond. Button rows give
tick and down mask, bit 6 for Power. Power releases at the first loop sample.
The IMU fields mean begin, standby, has gyro and tick. The RTC fields are
tick and UTC calendar. Time gives persisted floor and initial system epoch.
The gauge percentage comes from the stock case contract. Raw voltage and
current are unknown. Busy gives the three controller levels. Services give radio running,
radio stopping, Wi-Fi, USB and console state. Render gives loop turns,
CPU MHz and the battery capacity step. Navigation gives the sleep
deadline, first loop tick and Power start. The last two rows are the 18 board probes and the
704 bytes starting at vibration before xp_settings_read changes them.
They contain only fields from xp_settings_table.h and no native addresses.

`way.tsv` records the first edge number, consecutive count and target.
The boundary trace selected entries into or out of the linked Rust archive
[4216972a,42313a50) through the power unlock after Home. Keep the setup
names for aliased FNV and ABI addresses, the field names for callback
slots and the same platform operation names as the host guards. Group
allocation and release by operation across the libc, aligned and normal
heap entries. Include every call and preserve each allocation position.
Returns (including interrupt returns), interior jumps and logging text
are outside the list.

The setup prefix through edge 4671 is unchanged. The continuation uses
a longer parent recording stopped after the Home band log and settled
shot. Edge numbers refer to these recordings. During render the loop
task has one `release.tsv` turn followed by 198 identical `idle.tsv`
turns. All 199 are checked. The shorter original capture includes the
start of turn 14. The two streams can interleave at different bus writes.

`wire` holds the guest transactions through Home, with the RESET timestamp
removed. `home.z` is the zlib-compressed settled 528 by 792 guest shot
transposed and packed as 792 by 528 monochrome pixels, most significant
bit first. The panel sends native rows in descending order. The final
card digest in `card.sha256` belongs to the capture with this exact seed.
Neither picture nor digest is an input to the probe.

The fault case in `held-buttons.txt` replaces the button script with the
same power press plus Up (bit 4). The repeated sample lasts through setup.
The other failure cases modify only the cloned image or its write policy.
