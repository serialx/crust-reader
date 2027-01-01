//! The cache key includes DOS time and the first cluster. sdmmc-async
//! resolves long names but does not expose DOS timestamps. Use its directory
//! order to read just the matching record. All mutations go through Volume.
use super::Result;
use crate::sd::{BlockDevice, BlockWrite, Error};
use alloc::{rc::Rc, vec::Vec};
use embassy_sync::{blocking_mutex::raw::NoopRawMutex, mutex::Mutex};

// A repeated LAST fragment confuses SdFat's lookup. It consumes the second
// fragment as a broken continuation, so only the short alias of that set
// is addressable. sdmmc-async instead restarts the long name. Keep those
// occupied slots and aliases, but present the repeated fragment as a volume
// label (ignored by lookup). Only an unchanged slot gets translated back.
// Neither the fragments nor the file data are repaired on the card.
struct Fragment {
    sector: u32,
    offset: usize,
    bytes: [u8; 32],
}

const LABEL: u8 = 0x08;
const LONG_NAME: u8 = 0x0f;
impl Fragment {
    fn translate(&self, data: &mut [u8; 512], from: u8, to: u8) {
        let slot = &mut data[self.offset..self.offset + 32];
        if slot[11] == from && slot[..11] == self.bytes[..11] && slot[12..] == self.bytes[12..] {
            slot[11] = to;
        }
    }
}

struct Device<D> {
    card: D,
    hidden: Vec<Fragment>,
}

pub(super) struct Media<D>(Rc<Mutex<NoopRawMutex, Device<D>>>);

impl<D> Media<D> {
    pub(super) fn new(d: D) -> Self {
        Self(Rc::new(Mutex::new(Device {
            card: d,
            hidden: Vec::new(),
        })))
    }
    pub(super) fn release(self) -> Option<D> {
        // The raw owner sees every physical directory entry, including
        // aliases which are deliberately hidden from filesystem lookup.
        Some(Rc::try_unwrap(self.0).ok()?.into_inner().card)
    }

    pub(super) fn reader(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}
impl<D: BlockDevice> BlockDevice for Media<D> {
    type Error = D::Error;
    async fn read_block(
        &mut self,
        block: u32,
        buf: &mut [u8; 512],
    ) -> core::result::Result<(), D::Error> {
        let mut device = self.0.lock().await;
        device.card.read_block(block, buf).await?;
        for item in device.hidden.iter().filter(|x| x.sector == block) {
            item.translate(buf, LONG_NAME, LABEL);
        }
        Ok(())
    }
    async fn num_blocks(&mut self) -> core::result::Result<u32, D::Error> {
        self.0.lock().await.card.num_blocks().await
    }
}
impl<D: BlockWrite> BlockWrite for Media<D> {
    async fn write_block(
        &mut self,
        block: u32,
        buf: &[u8; 512],
    ) -> core::result::Result<(), D::Error> {
        let mut device = self.0.lock().await;
        if !device.hidden.iter().any(|x| x.sector == block) {
            return device.card.write_block(block, buf).await;
        }
        let mut physical = *buf;
        for item in device.hidden.iter().filter(|x| x.sector == block) {
            item.translate(&mut physical, LABEL, LONG_NAME);
        }
        device.card.write_block(block, &physical).await
    }
}

fn le16(b: &[u8], offset: usize) -> u32 {
    u32::from(u16::from_le_bytes([b[offset], b[offset + 1]]))
}
fn le32(b: &[u8], offset: usize) -> u32 {
    le16(b, offset) | (le16(b, offset + 2) << 16)
}

pub(super) struct Geometry {
    fat: u32,
    data: u32,
    sectors: u32,
    count: u32,
    pub(super) root: u32,
    exfat: bool,
}
impl Geometry {
    pub(super) async fn load<D: BlockDevice>(device: &mut D) -> Result<Self, D::Error> {
        let mut sector = [0; 512];
        device
            .read_block(0, &mut sector)
            .await
            .map_err(Error::Device)?;
        let mut start = 0;
        if &sector[3..11] != b"EXFAT   " && le16(&sector, 11) != 512 {
            let entry = sector[446..510]
                .as_chunks::<16>()
                .0
                .iter()
                .find(|p| p[4] != 0 && le32(*p, 8) != 0)
                .ok_or(Error::NoPartition)?;
            start = le32(entry, 8);
            device
                .read_block(start, &mut sector)
                .await
                .map_err(Error::Device)?;
        }
        let exfat = &sector[3..11] == b"EXFAT   ";
        let (fat, data, sectors, count, root) = if exfat {
            (
                le32(&sector, 80),
                le32(&sector, 88),
                1u32.checked_shl(sector[109].into())
                    .ok_or(Error::BadGeometry)?,
                le32(&sector, 92),
                le32(&sector, 96),
            )
        } else {
            let fat = le16(&sector, 14);
            let data = le32(&sector, 36)
                .checked_mul(sector[16].into())
                .and_then(|n| n.checked_add(fat))
                .ok_or(Error::BadGeometry)?;
            let sectors = u32::from(sector[13]);
            let total = if le16(&sector, 19) != 0 {
                le16(&sector, 19)
            } else {
                le32(&sector, 32)
            };
            let count = total
                .checked_sub(data)
                .and_then(|n| n.checked_div(sectors))
                .ok_or(Error::BadGeometry)?;
            (fat, data, sectors, count, le32(&sector, 44))
        };
        let data = data.checked_add(start).ok_or(Error::BadGeometry)?;
        let fat = fat.checked_add(start).ok_or(Error::BadGeometry)?;
        let capacity = device.num_blocks().await.map_err(Error::Device)?;
        if fat >= data
            || count == 0
            || count > 0x0fff_fff5
            || u64::from(data) + u64::from(count) * u64::from(sectors) > u64::from(capacity)
        {
            return Err(Error::BadGeometry);
        }
        Ok(Self {
            fat,
            data,
            sectors,
            count,
            root,
            exfat,
        })
    }
    pub(super) fn format(&self, fixed_root: bool) -> &'static str {
        if fixed_root {
            "FAT16"
        } else if self.exfat {
            "exFAT"
        } else {
            "FAT32"
        }
    }
    pub(super) fn bytes(&self) -> u64 {
        self.bytes_for(self.count)
    }
    fn bytes_for(&self, clusters: u32) -> u64 {
        u64::from(clusters) * u64::from(self.sectors) * 512
    }
    pub(super) fn start<E>(&self, cluster: u32) -> Result<u32, E> {
        let i = cluster.wrapping_sub(2);
        if i >= self.count {
            return Err(Error::InvalidCluster);
        }
        Ok(self.data + i * self.sectors)
    }
    async fn next<D: BlockDevice>(
        &self,
        device: &mut D,
        cluster: u32,
        sector: &mut [u8; 512],
    ) -> Result<u32, D::Error> {
        let block = self
            .fat
            .checked_add(cluster / 128)
            .filter(|n| *n < self.data)
            .ok_or(Error::BadGeometry)?;
        device
            .read_block(block, sector)
            .await
            .map_err(Error::Device)?;
        let next = le32(sector, cluster as usize % 128 * 4) & 0x0fff_ffff;
        if self.exfat && next == 0 {
            Ok(cluster + 1)
        } else {
            Ok(next)
        }
    }

    // Inspect only known directory clusters, never an arbitrary data block.
    // The prior slot can be in the preceding sector or cluster.
    pub(super) async fn inspect_names<D: BlockDevice>(
        &self,
        device: &mut Media<D>,
        mut dir: u32,
    ) -> Result<(), D::Error> {
        if self.exfat {
            return Ok(());
        }
        let mut previous = [0; 32];
        let mut data = [0; 512];
        for _ in 0..self.count {
            let start = self.start(dir)?;
            for sector in start..start + self.sectors {
                device
                    .read_block(sector, &mut data)
                    .await
                    .map_err(Error::Device)?;
                for (i, slot) in data.as_chunks::<32>().0.iter().enumerate() {
                    if slot[0] == 0 {
                        return Ok(());
                    }
                    if slot[0] == 0x41 && slot[11] == LONG_NAME && *slot == previous {
                        let mut d = device.0.lock().await;
                        d.hidden.try_reserve(1).map_err(|_| Error::NoSpace)?;
                        d.hidden.push(Fragment {
                            sector,
                            offset: i * 32,
                            bytes: *slot,
                        });
                        previous = [0; 32];
                    } else {
                        previous = *slot;
                    }
                }
            }
            dir = self.next(device, dir, &mut data).await?;
            if dir >= 0x0fff_fff8 {
                return Ok(());
            }
        }
        Err(Error::InvalidCluster)
    }

    pub(super) async fn modified<D: BlockDevice>(
        &self,
        device: &mut D,
        mut dir: u32,
        mut ordinal: usize,
    ) -> Result<u32, D::Error> {
        let mut sector = [0; 512];
        for _ in 0..self.count {
            let start = self.start(dir)?;
            for offset in 0..self.sectors {
                device
                    .read_block(start + offset, &mut sector)
                    .await
                    .map_err(Error::Device)?;
                for row in sector.as_chunks::<32>().0 {
                    if row[0] == 0 {
                        return Err(Error::NotFound);
                    }
                    if self.exfat {
                        if row[0] != 0x85 {
                            continue;
                        }
                    } else if row[0] == 0xe5 || row[11] & 8 != 0 || row[0] == b'.' {
                        continue;
                    }
                    if ordinal == 0 {
                        let stamp = le32(row, if self.exfat { 12 } else { 22 });
                        return Ok(if stamp >> 16 == 0 { 0 } else { stamp });
                    }
                    ordinal -= 1;
                }
            }
            dir = self.next(device, dir, &mut sector).await?;
        }
        Err(Error::InvalidCluster)
    }
    pub(super) async fn used<D: BlockDevice>(&self, device: &mut D) -> Result<u64, D::Error> {
        let mut sector = [0; 512];
        let mut used = 0;
        if !self.exfat {
            for index in 0..(self.count + 2).div_ceil(128) {
                if self.fat + index >= self.data {
                    return Err(Error::BadGeometry);
                }
                device
                    .read_block(self.fat + index, &mut sector)
                    .await
                    .map_err(Error::Device)?;
                for (i, entry) in sector.as_chunks::<4>().0.iter().enumerate() {
                    let c = index * 128 + i as u32;
                    if c >= 2 && c < self.count + 2 && u32::from_le_bytes(*entry) & 0x0fff_ffff != 0
                    {
                        used += 1;
                    }
                }
            }
        } else {
            let root = self.start(self.root)?;
            let mut bitmap = None;
            for i in 0..self.sectors {
                device
                    .read_block(root + i, &mut sector)
                    .await
                    .map_err(Error::Device)?;
                if let Some(entry) = sector
                    .as_chunks::<32>()
                    .0
                    .iter()
                    .find(|r| r[0] == 0x81 && r[1] & 1 == 0)
                {
                    bitmap = Some(le32(entry, 20));
                    break;
                }
            }
            let mut cluster = bitmap.ok_or(Error::BadGeometry)?;
            let mut remaining = self.count;
            while remaining > 0 {
                let first = self.start(cluster)?;
                for i in 0..self.sectors {
                    device
                        .read_block(first + i, &mut sector)
                        .await
                        .map_err(Error::Device)?;
                    for b in sector {
                        let bits = remaining.min(8);
                        used += (b & (u8::MAX >> (8 - bits))).count_ones();
                        remaining -= bits;
                        if remaining == 0 {
                            return Ok(self.bytes_for(used));
                        }
                    }
                }
                cluster = self.next(device, cluster, &mut sector).await?;
            }
        }
        Ok(self.bytes_for(used))
    }
}
