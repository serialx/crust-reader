//! FAT16 adapter for sdmmc-async. Present a FAT32 boot sector, two
//! 32-bit views per 16-bit FAT sector, and the fixed root as a chain of
//! synthetic clusters *after* the physical data. Cluster numbers, file
//! data and directory records stay in place. Never write a boot sector.
//!
//! A FAT16 root cannot grow. Writes to the synthetic chain and to padding
//! beyond its final entry are rejected. FAT32 and exFAT pass through.
use super::{Card, Result};
use crate::sd::{BlockDevice, BlockWrite, Error};

type Sector = [u8; 512];

#[derive(Debug, PartialEq, Eq)]
pub enum Fault<E> {
    Media(E),
    Geometry,
    OutsideVolume,
    FixedRoot,
    InvalidLink,
}

#[derive(Debug)]
pub struct Disk<D> {
    device: D,
    layout: Option<Layout>,
    scratch: Sector,
}

#[derive(Clone, Copy, Debug)]
struct Layout {
    fat_start: u32,
    fat_size: u32,
    copies: u32,
    root_start: u32,
    data_start: u32,
    count: u32,
    root_clusters: u32,
    cluster: u32,
    view_fat: u32,
}

enum Address {
    Boot,
    Table {
        sector: Option<u32>,
        half: usize,
        index: u32,
    },
    Real(u32),
    Padding,
    Outside,
}

fn word(b: &Sector, offset: usize) -> u32 {
    u32::from(u16::from_le_bytes([b[offset], b[offset + 1]]))
}
fn long(b: &Sector, offset: usize) -> u32 {
    word(b, offset) | word(b, offset + 2) << 16
}
fn boot(b: &Sector) -> bool {
    matches!(b[0], 0xe9 | 0xeb) && word(b, 11) == 512 && b[510..] == [0x55, 0xaa]
}

impl Layout {
    fn detect<E>(
        b: &Sector,
        start: u32,
        limit: u32,
    ) -> core::result::Result<Option<Self>, Fault<E>> {
        if !boot(b) || word(b, 17) == 0 || word(b, 22) == 0 {
            return Ok(None);
        }
        let cluster = u32::from(b[13]);
        let reserved = word(b, 14);
        let copies = u32::from(b[16]);
        let roots = word(b, 17);
        let fat_size = word(b, 22);
        let total = match word(b, 19) {
            0 => long(b, 32),
            sectors => sectors,
        };
        if !cluster.is_power_of_two()
            || !(1..=2).contains(&copies)
            || reserved == 0
            || !roots.is_multiple_of(16)
            || total > limit
        {
            return Err(Fault::Geometry);
        }
        let root_sectors = roots / 16;
        let overhead = reserved + copies * fat_size + root_sectors;
        let count = total.checked_sub(overhead).ok_or(Fault::Geometry)? / cluster;
        if !(4085..65525).contains(&count) || fat_size * 256 < count + 2 {
            return Err(Fault::Geometry);
        }
        let root_clusters = root_sectors.div_ceil(cluster);
        Ok(Some(Self {
            fat_start: start + reserved,
            fat_size,
            copies,
            root_start: start + overhead - root_sectors,
            data_start: start + overhead,
            count,
            root_clusters,
            cluster,
            view_fat: (count + root_clusters + 2).div_ceil(128),
        }))
    }
    fn virtual_data(self) -> u32 {
        1 + self.copies * self.view_fat
    }
    fn total(self) -> u32 {
        self.virtual_data() + (self.count + self.root_clusters) * self.cluster
    }
    fn root(self) -> u32 {
        self.count + 2
    }
    fn header(self, b: &mut Sector) {
        b.fill(0);
        b[..3].copy_from_slice(&[0xeb, 0x58, 0x90]);
        b[3..11].copy_from_slice(b"MSDOS5.0");
        b[11..17].copy_from_slice(&[0, 2, self.cluster as u8, 1, 0, self.copies as u8]);
        b[21] = 0xf8;
        b[32..36].copy_from_slice(&self.total().to_le_bytes());
        b[36..40].copy_from_slice(&self.view_fat.to_le_bytes());
        b[44..48].copy_from_slice(&self.root().to_le_bytes());
        b[82..90].copy_from_slice(b"FAT32   ");
        b[510..].copy_from_slice(&[0x55, 0xaa]);
    }
    fn locate(self, lba: u32) -> Address {
        if lba == 0 {
            return Address::Boot;
        }
        if lba >= self.total() {
            return Address::Outside;
        }
        if lba < self.virtual_data() {
            let copy = (lba - 1) / self.view_fat;
            let view = (lba - 1) % self.view_fat;
            let index = view * 128;
            let sector =
                (index < self.root()).then(|| self.fat_start + copy * self.fat_size + view / 2);
            return Address::Table {
                sector,
                half: (view % 2) as usize * 256,
                index,
            };
        }
        let delta = lba - self.virtual_data();
        if delta < self.count * self.cluster {
            return Address::Real(self.data_start + delta);
        }
        let at = self.root_start + (delta - self.count * self.cluster);
        if at >= self.data_start {
            Address::Padding
        } else {
            Address::Real(at)
        }
    }
    fn entry(self, index: u32, physical: u32) -> u32 {
        if index == 1 {
            // FAT[1] carries CleanShut and HardErr at bits 15 and 14 in
            // FAT16 and at 27 and 26 in FAT32.
            return (physical & 0xc000) << 12 | 0x03ff_c000 | (physical & 0x3fff);
        }
        if index < self.root() {
            if physical >= 0xfff0 {
                physical | 0x0fff_0000
            } else {
                physical
            }
        } else if index + 1 < self.root() + self.root_clusters {
            index + 1
        } else {
            0x0fff_ffff
        }
    }
    fn expand(self, index: u32, half: usize, source: &Sector, out: &mut Sector) {
        for (i, dst) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            *dst = self
                .entry(index + i as u32, word(source, half + i * 2))
                .to_le_bytes();
        }
    }
    fn compact<E>(
        self,
        index: u32,
        half: usize,
        data: &Sector,
        out: &mut Sector,
    ) -> core::result::Result<bool, Fault<E>> {
        let mut dirty = false;
        for (i, src) in data.as_chunks::<4>().0.iter().enumerate() {
            let id = index + i as u32;
            let at = half + i * 2;
            let value = u32::from_le_bytes(*src) & 0x0fff_ffff;
            if value == self.entry(id, word(out, at)) {
                continue;
            }
            if id == 1 {
                let old = word(out, at);
                if (self.entry(1, old) ^ value) & 0x03ff_ffff != 0 {
                    return Err(Fault::InvalidLink);
                }
                let flags = ((value >> 12) & 0xc000) | (old & 0x3fff);
                out[at..at + 2].copy_from_slice(&(flags as u16).to_le_bytes());
                dirty = true;
                continue;
            }
            if id == 0 || id >= self.root() {
                return Err(Fault::FixedRoot);
            }
            if value != 0 && !(2..self.root().min(0xfff0)).contains(&value) && value < 0x0fff_fff8 {
                return Err(Fault::InvalidLink);
            }
            out[at..at + 2].copy_from_slice(&(value as u16).to_le_bytes());
            dirty = true;
        }
        Ok(dirty)
    }
}

impl<D: BlockDevice> Disk<D> {
    /// A host owns the original medium after unmount. A FAT16 view has
    /// synthetic addresses and must never be exposed as a USB drive.
    pub fn into_inner(self) -> D {
        self.device
    }

    async fn new(mut device: D) -> core::result::Result<Self, Fault<D::Error>> {
        let blocks = device.num_blocks().await.map_err(Fault::Media)?;
        let mut scratch = [0; 512];
        device
            .read_block(0, &mut scratch)
            .await
            .map_err(Fault::Media)?;
        let (mut start, mut limit) = (0, blocks);
        if !boot(&scratch) && &scratch[3..11] != b"EXFAT   " && scratch[510..] == [0x55, 0xaa] {
            for i in (446..510).step_by(16) {
                let kind = scratch[i + 4];
                if kind == 0 {
                    continue;
                }
                if matches!(kind, 4 | 6 | 14) {
                    start = long(&scratch, i + 8);
                    limit = long(&scratch, i + 12);
                    if start == 0 || start >= blocks || limit > blocks - start {
                        return Err(Fault::Geometry);
                    }
                    device
                        .read_block(start, &mut scratch)
                        .await
                        .map_err(Fault::Media)?;
                }
                break;
            }
        }
        let layout = Layout::detect(&scratch, start, limit)?;
        Ok(Self {
            device,
            layout,
            scratch,
        })
    }
}

impl<D: BlockDevice> BlockDevice for Disk<D> {
    type Error = Fault<D::Error>;
    async fn num_blocks(&mut self) -> core::result::Result<u32, Self::Error> {
        if let Some(layout) = self.layout {
            Ok(layout.total())
        } else {
            self.device.num_blocks().await.map_err(Fault::Media)
        }
    }
    async fn read_block(
        &mut self,
        lba: u32,
        buf: &mut Sector,
    ) -> core::result::Result<(), Self::Error> {
        let Some(layout) = self.layout else {
            return self.device.read_block(lba, buf).await.map_err(Fault::Media);
        };
        match layout.locate(lba) {
            Address::Boot => layout.header(buf),
            Address::Table {
                sector,
                half,
                index,
            } => {
                if let Some(at) = sector {
                    self.device
                        .read_block(at, &mut self.scratch)
                        .await
                        .map_err(Fault::Media)?;
                }
                layout.expand(index, half, &self.scratch, buf);
            }
            Address::Real(at) => self
                .device
                .read_block(at, buf)
                .await
                .map_err(Fault::Media)?,
            Address::Padding => buf.fill(0),
            Address::Outside => return Err(Fault::OutsideVolume),
        }
        Ok(())
    }
}

impl<D: BlockWrite> BlockWrite for Disk<D> {
    async fn write_block(
        &mut self,
        lba: u32,
        buf: &Sector,
    ) -> core::result::Result<(), Self::Error> {
        let Some(layout) = self.layout else {
            return self
                .device
                .write_block(lba, buf)
                .await
                .map_err(Fault::Media);
        };
        match layout.locate(lba) {
            Address::Table {
                sector: Some(at),
                half,
                index,
            } => {
                self.device
                    .read_block(at, &mut self.scratch)
                    .await
                    .map_err(Fault::Media)?;
                if layout.compact(index, half, buf, &mut self.scratch)? {
                    self.device
                        .write_block(at, &self.scratch)
                        .await
                        .map_err(Fault::Media)?;
                }
            }
            Address::Real(at) => self
                .device
                .write_block(at, buf)
                .await
                .map_err(Fault::Media)?,
            _ => return Err(Fault::OutsideVolume),
        }
        Ok(())
    }
}

/// Mount any of the three product formats. Exclude the fixed root from
/// both space counters, just as SdFat does.
pub async fn mount<D: BlockWrite>(device: D) -> Result<Card<Disk<D>>, Fault<D::Error>> {
    let disk = Disk::new(device).await.map_err(Error::Device)?;
    let overhead = disk
        .layout
        .map_or(0, |l| u64::from(l.root_clusters * l.cluster) * 512);
    let mut card = Card::mount(disk).await?;
    // Check names needed before the first application save. An ambiguous
    // card uses the existing SD error page, without opening it for writes.
    if card.unique("/", [".crosspoint"]).await?[0] {
        card.unique(
            "/.crosspoint",
            [
                "settings.json",
                "recent.json",
                "state.json",
                "reading_sessions.jsonl",
                "library.idx",
                "library.dirty",
            ],
        )
        .await?;
    }
    card.directory_bytes = overhead;
    Ok(card)
}
