use crust_drivers::{
    card::{CREATE, Card, EXCLUSIVE, WRITE},
    sd::{BlockDevice, BlockWrite, Error, testing::RamCard},
};
use embassy_futures::block_on;

// A small superfloppy with two FATs, an empty root, one sector per cluster
// and no optional FSInfo sector. Data sectors start at sector 48.
fn fixture() -> RamCard {
    let mut disk = vec![0; 512 * 512];
    disk[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
    disk[11..17].copy_from_slice(&[0, 2, 1, 32, 0, 2]);
    disk[21] = 0xf8;
    disk[32..36].copy_from_slice(&512u32.to_le_bytes());
    disk[36] = 8;
    disk[44] = 2;
    disk[82..90].copy_from_slice(b"FAT32   ");
    disk[510..512].copy_from_slice(&[0x55, 0xaa]);
    for sector in [32, 40] {
        let start = sector * 512;
        for (i, v) in [0x0fff_fff8u32, 0x0fff_ffff, 0x0fff_ffff]
            .into_iter()
            .enumerate()
        {
            disk[start + i * 4..start + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }
    RamCard::new(disk)
}

#[test]
fn cursors_and_file_errors() {
    block_on(async {
        let mut card = Card::mount(blank()).await.unwrap();
        assert_eq!(card.format(), "FAT32");
        assert_eq!(card.open("/gone", 0).await, Err(Error::NotFound));
        let file = card.open("/story.txt", CREATE | WRITE).await.unwrap();
        assert_eq!(
            card.open("/story.txt", CREATE | WRITE | EXCLUSIVE).await,
            Err(Error::AlreadyExists)
        );
        let bytes = vec![77; 1537];
        assert_eq!(card.write(file, &bytes).await.unwrap(), bytes.len());
        card.close(file).await.unwrap();
        assert!(card.read(file, &mut [0; 1]).await.is_err());
        let dir = card.open("/", 0).await.unwrap();
        let item = card.next(dir).await.unwrap();
        assert_eq!(card.size(item), 1537);
        assert!(card.write(item, &[1]).await.is_err());
        card.seek(item, 1536).await.unwrap();
        let mut out = [0; 2];
        assert_eq!(card.read(item, &mut out).await.unwrap(), 1);
        assert_eq!(out, [77, 0]);
        assert_eq!(card.next(dir).await.unwrap(), 0);
        card.seek(dir, 0).await.unwrap();
        assert_ne!(card.next(dir).await.unwrap(), 0);
    });
}

#[test]
fn replace_recovers_a_backup_and_preserves_siblings() {
    block_on(async {
        let mut card = Card::mount(blank()).await.unwrap();
        card.mkdir("/books/été", true).await.unwrap();
        let name = "/books/été/position.bin";
        card.atomic(name, b"first").await.unwrap();
        card.rename(name, "/books/été/position.bin.bak")
            .await
            .unwrap();
        card.atomic("/books/catalog", b"known").await.unwrap();
        card.atomic(name, b"second").await.unwrap();
        assert!(!card.exists("/books/été/position.bin.bak").await);
        assert!(!card.exists("/books/été/position.bin.tmp").await);
        assert!(card.remove("/books", true).await.is_err());
        let file = card.open(name, 0).await.unwrap();
        let mut out = [0; 6];
        assert_eq!(card.read(file, &mut out).await.unwrap(), 6);
        assert_eq!(&out, b"second");
        assert!(card.exists("/books/catalog").await);
    });
}

#[test]
fn cache_identity_preserves_dos_time_and_first_cluster() {
    block_on(async {
        let mut dev = blank();
        let mut root = [0; 512];
        dev.read_block(48, &mut root).await.unwrap();
        root[..11].copy_from_slice(b"PRIOR   TXT");
        root[11] = 0x20;
        root[32] = 0xe5;
        root[64..75].copy_from_slice(b"STORY   TXT");
        root[75] = 0x20;
        root[86..90].copy_from_slice(&0x58212810u32.to_le_bytes());
        root[90] = 3;
        root[92] = 1;
        dev.write_block(48, &root).await.unwrap();
        let mut card = Card::mount(dev).await.unwrap();
        assert_eq!(card.bytes(), 464 * 512);
        assert_eq!(card.used().await.unwrap(), 512);
        let file = card.open("/STORY.TXT", 0).await.unwrap();
        assert_eq!(card.metadata(file).await.unwrap(), (3, 0x58212810));
        card.close(file).await.unwrap();
        assert_eq!(card.metadata(file).await, Err(Error::InvalidOperation));
    });
}

#[cfg(not(feature = "sdmmc"))]
type Media = RamCard;
#[cfg(feature = "sdmmc")]
type Media = crust_drivers::native_sd::Slot<Model>;

fn media(disk: RamCard) -> Media {
    #[cfg(feature = "sdmmc")]
    return crust_drivers::native_sd::Slot(Model(disk));
    #[cfg(not(feature = "sdmmc"))]
    disk
}

fn image(disk: &Media) -> &[u8] {
    #[cfg(feature = "sdmmc")]
    return disk.0.0.image();
    #[cfg(not(feature = "sdmmc"))]
    disk.image()
}

fn blank() -> Media {
    media(fixture())
}

#[cfg(feature = "sdmmc")]
struct Model(RamCard);

#[cfg(feature = "sdmmc")]
impl block_device_driver::BlockDevice<512> for Model {
    type Error = ();
    type Align = aligned::A4;
    async fn size(&mut self) -> Result<u64, Self::Error> {
        Ok(self.0.image().len() as u64)
    }
    async fn read(
        &mut self,
        lba: u32,
        data: &mut [aligned::Aligned<Self::Align, [u8; 512]>],
    ) -> Result<(), Self::Error> {
        if lba as usize >= self.0.image().len() / 512 {
            return Err(());
        }
        assert_eq!(data.len(), 1);
        assert_eq!(data.as_ptr().addr() % 4, 0);
        self.0.read_block(lba, &mut data[0]).await.map_err(|_| ())
    }
    async fn write(
        &mut self,
        lba: u32,
        data: &[aligned::Aligned<Self::Align, [u8; 512]>],
    ) -> Result<(), Self::Error> {
        if lba as usize >= self.0.image().len() / 512 {
            return Err(());
        }
        assert_eq!(data.len(), 1);
        assert_eq!(data.as_ptr().addr() % 4, 0);
        self.0.write_block(lba, &data[0]).await.map_err(|_| ())
    }
}

#[test]
fn raw_owner_sees_the_drained_writer_and_block_errors() {
    block_on(async {
        let mut card = Card::mount(blank()).await.unwrap();
        let file = card.open("/file", CREATE | WRITE).await.unwrap();
        card.write(file, b"writer").await.unwrap();
        let mut device = card.unmount().await.unwrap();
        assert_eq!(device.num_blocks().await.unwrap(), 512);
        let mut sector = [0; 512];
        // Only the native slot can signal a bus error. The ordinary
        // sdmmc-async test disk is infallible and pads past EOF with zero.
        #[cfg(feature = "sdmmc")]
        {
            assert!(device.read_block(512, &mut sector).await.is_err());
            assert!(device.write_block(512, &sector).await.is_err());
        }
        #[cfg(not(feature = "sdmmc"))]
        {
            sector.fill(0xff);
            device.read_block(512, &mut sector).await.unwrap();
            assert_eq!(sector, [0; 512]);
        }
        let mut card = Card::mount(device).await.unwrap();
        let file = card.open("/file", 0).await.unwrap();
        assert_eq!(card.read(file, &mut sector).await.unwrap(), 6);
        assert_eq!(&sector[..6], b"writer");
    });
}

// Keep the medium alive across unmount so the next boot sees only flushed data.
struct Shared<'a> {
    disk: &'a mut Media,
    reject: &'a std::cell::Cell<bool>,
    writes: &'a std::cell::Cell<usize>,
}
impl BlockDevice for Shared<'_> {
    type Error = ();
    async fn num_blocks(&mut self) -> Result<u32, ()> {
        self.disk.num_blocks().await.map_err(|_| ())
    }
    async fn read_block(&mut self, block: u32, data: &mut [u8; 512]) -> Result<(), ()> {
        self.disk.read_block(block, data).await.map_err(|_| ())
    }
}
impl BlockWrite for Shared<'_> {
    async fn write_block(&mut self, block: u32, data: &[u8; 512]) -> Result<(), ()> {
        self.writes.set(self.writes.get() + 1);
        if self.reject.replace(false) {
            return Err(());
        }
        self.disk.write_block(block, data).await.map_err(|_| ())
    }
}

#[test]
fn sleep_drains_open_writers_and_reports_the_first_failure() {
    block_on(async {
        for fail in [false, true] {
            let mut disk = blank();
            let reject = std::cell::Cell::new(false);
            let writes = std::cell::Cell::new(0);
            let mut card = Card::mount(Shared {
                disk: &mut disk,
                reject: &reject,
                writes: &writes,
            })
            .await
            .unwrap();
            let first = card.open("/state", CREATE | WRITE).await.unwrap();
            let second = card.open("/frame", CREATE | WRITE).await.unwrap();
            card.write(first, b"state").await.unwrap();
            card.write(second, b"frame").await.unwrap();
            writes.set(0);
            reject.set(fail);
            assert_eq!(card.shutdown().await.is_err(), fail);
            assert!(writes.get() >= 2);
            let mut boot = Card::mount(disk).await.unwrap();
            let second = boot.open("/frame", 0).await.unwrap();
            let mut data = [0; 5];
            assert_eq!(boot.read(second, &mut data).await.unwrap(), 5);
            assert_eq!(&data, b"frame");
        }
    });
}

// A real FAT16 geometry, including a fixed root and reserved media entries.
// Also exercise its MBR location and sentinels outside the volume.
fn fat16(start: usize) -> RamCard {
    let mut disk = vec![0; (start + 8192 + 1) * 512];
    if start != 0 {
        disk[450] = 6;
        disk[454..458].copy_from_slice(&(start as u32).to_le_bytes());
        disk[458..462].copy_from_slice(&8192u32.to_le_bytes());
        disk[510..512].copy_from_slice(&[0x55, 0xaa]);
    }
    disk[(start + 8192) * 512..].fill(0x96);
    let b = &mut disk[start * 512..];
    b[..3].copy_from_slice(&[0xeb, 0x3c, 0x90]);
    b[11..17].copy_from_slice(&[0, 2, 1, 1, 0, 2]);
    b[17..19].copy_from_slice(&512u16.to_le_bytes());
    b[19..21].copy_from_slice(&8192u16.to_le_bytes());
    b[21] = 0xf8;
    b[22] = 32;
    b[54..62].copy_from_slice(b"FAT16   ");
    b[510..512].copy_from_slice(&[0x55, 0xaa]);
    for at in [512, 33 * 512] {
        b[at..at + 4].copy_from_slice(&[0xf8, 0xff, 0xff, 0xff]);
    }
    RamCard::new(disk)
}

#[test]
fn fat16_keeps_physical_clusters_and_both_mirrors_across_remount() {
    use crust_drivers::card::mount;
    block_on(async {
        for start in [0, 63] {
            let mut disk = media(fat16(start));
            let boot = image(&disk)[..(start + 1) * 512].to_vec();
            let mut card = mount(&mut disk).await.unwrap();
            assert_eq!(card.format(), "FAT16");
            assert_eq!(card.bytes(), (8192 - 97) * 512);
            assert_eq!(card.used().await.unwrap(), 0);
            let bytes = vec![0x42; 512 * 300 + 7];
            card.atomic("/A long name.epub", &bytes).await.unwrap();
            card.mkdir("/book/folder", true).await.unwrap();
            card.atomic("/book/folder/cache", b"first").await.unwrap();
            card.atomic("/book/folder/cache", b"second").await.unwrap();
            assert!(card.remove("/book", true).await.is_err());
            let raw = card.unmount().await.unwrap().into_inner();
            let mut block = [0; 512];
            raw.read_block(start as u32, &mut block).await.unwrap();
            assert_eq!(&block[54..62], b"FAT16   ");
            assert_eq!(&image(&disk)[..boot.len()], boot);
            let physical = &image(&disk)[start * 512..];
            assert_eq!(&physical[512..33 * 512], &physical[33 * 512..65 * 512]);
            assert_eq!(&physical[97 * 512..97 * 512 + bytes.len()], bytes);
            assert!(physical[8192 * 512..].iter().all(|&b| b == 0x96));
            let mut card = mount(&mut disk).await.unwrap();
            let f = card.open("/A long name.epub", 0).await.unwrap();
            assert_eq!(card.metadata(f).await.unwrap().0, 2);
            assert_eq!(card.used().await.unwrap(), 304 * 512);
            let mut out = vec![0; bytes.len()];
            assert_eq!(card.read(f, &mut out).await.unwrap(), bytes.len());
            assert_eq!(out, bytes);
            card.close(f).await.unwrap();
            card.remove("/A long name.epub", false).await.unwrap();
            assert_eq!(card.used().await.unwrap(), 3 * 512);
        }
    });
}

#[test]
fn fat16_rejects_bad_geometry_without_a_write() {
    block_on(async {
        let mut bytes = fat16(63).into_image();
        bytes[458..462].copy_from_slice(&10u32.to_le_bytes());
        let mut disk = media(RamCard::new(bytes.clone()));
        assert!(crust_drivers::card::mount(&mut disk).await.is_err());
        assert_eq!(image(&disk), bytes);
    });
}

#[test]
fn reader_state_survives_long_name_replacement_at_every_sector_offset() {
    // A 10-byte name, and the .tmp and .bak names (14 bytes), take
    // different numbers of long directory entries. Leave holes on both
    // sides, then remount after each state save.
    block_on(async {
        const STATE: &str = "/.crosspoint/state.json";
        for offset in 0..16 {
            let mut disk = blank();
            {
                let mut card = Card::mount(&mut disk).await.unwrap();
                card.mkdir("/.crosspoint", false).await.unwrap();
                for index in 0..offset {
                    let file = card
                        .open(&format!("/.crosspoint/i{index}"), CREATE | WRITE)
                        .await
                        .unwrap();
                    card.close(file).await.unwrap();
                }
                card.atomic(STATE, &[0; 183]).await.unwrap();
                card.atomic("/.crosspoint/recent.json", &[1; 110])
                    .await
                    .unwrap();
                card.atomic("/.crosspoint/reading_sessions.jsonl", &[19; 527])
                    .await
                    .unwrap();
                for index in (0..offset).step_by(3) {
                    card.remove(&format!("/.crosspoint/i{index}"), false)
                        .await
                        .unwrap();
                }
            }
            for count in 1..10 {
                let mut card = Card::mount(&mut disk).await.unwrap();
                let id = card.open(STATE, 0).await.unwrap();
                let mut data = [0; 220];
                let n = card.read(id, &mut data).await.unwrap();
                assert!(n >= 183);
                assert_eq!(&data[..n], &vec![count - 1; n]);
                card.close(id).await.unwrap();
                assert!(!card.exists("/.crosspoint/state.json.bak").await);
                assert!(!card.exists("/.crosspoint/state.json.tmp").await);
                let path = "/.crosspoint/reading_sessions.jsonl";
                let sibling = card.open(path, 0).await.unwrap();
                assert_eq!(card.size(sibling), 527);
                card.close(sibling).await.unwrap();
                card.atomic(STATE, &vec![count; 183 + usize::from(count) * 3])
                    .await
                    .unwrap();
            }
        }
    });
}

// SdFat enumeration can list a file by a long name that its lookup skips
// (two adjacent LAST fragments). A later, well-formed set then resolves by
// that same name. Give the two files distinct clusters and short aliases.
async fn ambiguous(parent: &str, extra_fragment: bool) -> Media {
    let mut disk = blank();
    let mut card = Card::mount(&mut disk).await.unwrap();
    card.mkdir(parent, false).await.unwrap();
    for name in ["state.json", "other.json"] {
        let file = card
            .open(&format!("{parent}/{name}"), CREATE | WRITE)
            .await
            .unwrap();
        card.write(file, name.as_bytes()).await.unwrap();
        card.close(file).await.unwrap();
    }
    drop(card);
    let mut sector = [0; 512];
    disk.read_block(49, &mut sector).await.unwrap();
    assert_eq!(&sector[96..107], b"STATE~1 JSO");
    assert_eq!(&sector[160..171], b"OTHER~1 JSO");
    sector.copy_within(64..96, 128);
    sector[160..171].copy_from_slice(b"STATE~2 JSO");
    sector[128 + 13] = sector[160..171]
        .iter()
        .fold(0u8, |s, &b| s.rotate_right(1).wrapping_add(b));
    if extra_fragment {
        sector.copy_within(64..192, 96);
    }
    disk.write_block(49, &sector).await.unwrap();
    disk
}

#[test]
fn duplicate_names_update_only_the_first_in_every_directory() {
    block_on(async {
        for folder in ["/.crosspoint", "/library"] {
            let mut disk = ambiguous(folder, false).await;
            let name = format!("{folder}/STATE.JSON");
            let mut before = [0; 512];
            disk.read_block(49, &mut before).await.unwrap();
            for bytes in [b"first".as_slice(), &[42u8; 1291], b"last"] {
                let mut card = crust_drivers::card::mount(&mut disk).await.unwrap();
                card.atomic(&name, bytes).await.unwrap();
                assert_eq!(card.replace("/missing", &name).await, Err(Error::NotFound));
                for (path, expected) in [
                    (&name, bytes),
                    (&format!("{folder}/STATE~2.JSO"), b"other.json".as_slice()),
                ] {
                    let id = card.open(path, 0).await.unwrap();
                    let mut data = vec![0; expected.len()];
                    assert_eq!(card.size(id), expected.len() as u64);
                    assert_eq!(card.read(id, &mut data).await.unwrap(), expected.len());
                    assert_eq!(data, expected);
                    card.close(id).await.unwrap();
                }
                for suffix in [".tmp", ".bak", ".bak.tmp"] {
                    assert!(!card.exists(&format!("{name}{suffix}")).await);
                }
                drop(card);
                let mut after = [0; 512];
                disk.read_block(49, &mut after).await.unwrap();
                assert_eq!(before[128..192], after[128..192]);
            }
        }
    });
}

#[test]
fn repeated_long_name_saves_the_entry_found_by_sdfat() {
    block_on(async {
        let mut disk = ambiguous("/.crosspoint", true).await;
        let mut before = [0; 512];
        disk.read_block(49, &mut before).await.unwrap();
        let path = "/.crosspoint/state.json";
        for expected in [b"other.json".as_slice(), b"saved"] {
            let mut card = crust_drivers::card::mount(&mut disk).await.unwrap();
            for (name, bytes) in [
                (path, expected),
                ("/.crosspoint/STATE~1.JSO", b"state.json".as_slice()),
            ] {
                let id = card.open(name, 0).await.unwrap();
                let mut data = [0; 32];
                let n = card.read(id, &mut data).await.unwrap();
                assert_eq!(&data[..n], bytes);
                card.close(id).await.unwrap();
            }
            card.atomic(path, b"saved").await.unwrap();
            let raw = card.unmount().await.unwrap().into_inner();
            let mut after = [0; 512];
            raw.read_block(49, &mut after).await.unwrap();
            assert_eq!(before[..160], after[..160]);
        }
    });
}

#[test]
fn a_failed_publish_restores_the_original_without_replacing_a_sibling() {
    block_on(async {
        let mut card = Card::mount(blank()).await.unwrap();
        card.atomic("/notes", b"first").await.unwrap();
        card.atomic("/other", b"second").await.unwrap();
        assert_eq!(
            card.replace("/missing", "/notes").await,
            Err(Error::NotFound)
        );
        assert_eq!(
            card.replace("/notes", "/NOTES").await,
            Err(Error::InvalidOperation)
        );
        assert!(!card.exists("/notes.bak").await);
        for (path, expected) in [
            ("/notes", b"first".as_slice()),
            ("/other", b"second".as_slice()),
        ] {
            let id = card.open(path, 0).await.unwrap();
            let mut data = [0; 16];
            let n = card.read(id, &mut data).await.unwrap();
            assert_eq!(&data[..n], expected);
            card.close(id).await.unwrap();
        }
    });
}

#[test]
fn repeated_fragments_are_recognized_across_a_cluster_boundary() {
    block_on(async {
        let mut disk = ambiguous("/.crosspoint", true).await;
        // The first subdirectory occupies cluster 3. Extend to cluster 6
        // and shift the two entries until the first fragment is slot 15.
        for sector in [32, 40] {
            let mut data = [0; 512];
            disk.read_block(sector, &mut data).await.unwrap();
            data[12..16].copy_from_slice(&6u32.to_le_bytes());
            data[24..28].copy_from_slice(&0x0fff_ffffu32.to_le_bytes());
            disk.write_block(sector, &data).await.unwrap();
        }
        let mut first = [0; 512];
        let mut next = [0; 512];
        disk.read_block(49, &mut first).await.unwrap();
        next[..128].copy_from_slice(&first[96..224]);
        first.copy_within(64..96, 480);
        for slot in first[64..480].as_chunks_mut::<32>().0 {
            slot[0] = 0xe5;
        }
        disk.write_block(49, &first).await.unwrap();
        disk.write_block(52, &next).await.unwrap();
        let mut card = crust_drivers::card::mount(&mut disk).await.unwrap();
        let path = "/.crosspoint/state.json";
        let id = card.open(path, 0).await.unwrap();
        let mut data = [0; 10];
        assert_eq!(card.read(id, &mut data).await.unwrap(), 10);
        assert_eq!(&data, b"other.json");
        card.close(id).await.unwrap();
        card.atomic(path, b"new").await.unwrap();
        drop(card);
        let mut data = [0; 512];
        disk.read_block(52, &mut data).await.unwrap();
        assert_eq!(next[..64], data[..64]);
    });
}

// Check through the raw directory entries, independently of Card::metadata.
// Dates on existing files must not change on flush, even after truncation.
#[test]
fn sdfat_directory_dates_across_writes_and_renames() {
    use crust_drivers::card::mount;
    use crust_drivers::sd::{Timestamp, Volume, testing::exfat_image_writable};

    fn old() -> Timestamp {
        Timestamp {
            year: 2024,
            month: 6,
            day: 19,
            hour: 17,
            minute: 3,
            second: 12,
        }
    }
    fn expected() -> u16 {
        let year = option_env!("CRUST_CARD_YEAR")
            .unwrap_or("1970")
            .parse::<u16>()
            .unwrap();
        if (1980..=2107).contains(&year) {
            ((year - 1980) << 9) | 33
        } else {
            0
        }
    }
    let stamp = [6 | (3 << 5), 136, 211, 88];
    let [lo, hi] = expected().to_le_bytes();
    let default = [0, 0, lo, hi];
    block_on(async {
        for (mut disk, root) in [(blank(), 48), (media(fat16(0)), 65)] {
            {
                let mut card = mount(&mut disk).await.unwrap();
                card.mkdir("/DIR", false).await.unwrap();
                let f = card.open("/OLD.TXT", WRITE | CREATE).await.unwrap();
                card.close(f).await.unwrap();
            }
            let mut bytes = image(&disk).to_vec();
            let dir = &mut bytes[root * 512..][..64];
            assert_eq!(&dir[14..18], &default);
            assert_eq!(&dir[18..20], &[lo, hi]);
            assert_eq!(&dir[22..26], &default);
            let file = &mut dir[32..];
            assert_eq!(&file[..11], b"OLD     TXT");
            file[13] = 49;
            file[14..18].copy_from_slice(&stamp);
            file[18..20].copy_from_slice(&[0x21, 0x58]);
            file[22..26].copy_from_slice(&[3, 0, 0x21, 0x50]);
            let mut disk = media(RamCard::new(bytes));
            {
                let mut card = mount(&mut disk).await.unwrap();
                let f = card.open("/OLD.TXT", WRITE).await.unwrap();
                card.write(f, &[1, 2, 3]).await.unwrap();
                card.truncate(f, 1).await.unwrap();
                card.close(f).await.unwrap();
                card.rename("/OLD.TXT", "/NEW.TXT").await.unwrap();
                assert!(card.rename("/MISSING", "/NEW.TXT").await.is_err());
            }
            let file = image(&disk)[root * 512..]
                .as_chunks::<32>()
                .0
                .iter()
                .find(|e| &e[..11] == b"NEW     TXT")
                .unwrap();
            assert_eq!(&file[13..20], &[49, 102, 136, 211, 88, 0x21, 0x58]);
            assert_eq!(&file[22..26], &[3, 0, 0x21, 0x50]);
        }

        let mut disk = media(RamCard::new(exfat_image_writable(&[])));
        {
            let mut volume = Volume::mount(&mut disk).await.unwrap();
            volume.set_clock(old);
            let mut f = volume.create_file("/OLD.TXT").await.unwrap();
            volume.write_file(&mut f, b"before").await.unwrap();
            volume.flush_file(&mut f).await.unwrap();
            volume.sync().await.unwrap();
        }
        let entry = |disk: &Media| {
            let raw = image(disk)
                .as_chunks::<32>()
                .0
                .iter()
                .find(|e| e[0] == 0x85 && e[1] == 2)
                .unwrap();
            raw[8..25].to_vec()
        };
        let original = entry(&disk);
        assert_eq!(original[..12], stamp.repeat(3));
        {
            let mut card = Card::mount(&mut disk).await.unwrap();
            let f = card.open("/OLD.TXT", WRITE).await.unwrap();
            card.write(f, b"after").await.unwrap();
            card.truncate(f, 3).await.unwrap();
            card.close(f).await.unwrap();
        }
        assert_eq!(entry(&disk), original);
        {
            let mut card = Card::mount(&mut disk).await.unwrap();
            card.rename("/OLD.TXT", "/NEW.TXT").await.unwrap();
        }
        assert_eq!(entry(&disk)[..12], default.repeat(3));
    });
}
