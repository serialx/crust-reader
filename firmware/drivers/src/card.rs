//! One mounted card. Only the storage task can access the volume or its
//! cursors. Handles cross the guest boundary as positive integer indices.
#[cfg(feature = "card-check")]
pub mod check;
mod fat16;
mod metadata;
mod ordered;
use crate::sd::{BlockWrite, Directory, Error, File, Volume};
use alloc::{string::String, vec::Vec};
pub use fat16::{Disk, Fault, mount};
use metadata::{Geometry, Media};

pub const CREATE: u32 = 1;
pub const EXCLUSIVE: u32 = 2;
pub const TRUNCATE: u32 = 4;
pub const END: u32 = 8;
pub const WRITE: u32 = 16;
pub const APPEND: u32 = 32;

enum Node {
    Dir {
        start: Directory,
        current: Directory,
        index: u64,
    },
    File {
        file: File,
        flags: u32,
        read_error: bool,
    },
}
struct Entry {
    path: String,
    node: Node,
}
pub struct Card<D: BlockWrite> {
    volume: Volume<Media<D>>,
    slots: Vec<Option<Entry>>,
    directory_bytes: u64,
    geometry: Geometry,
    media: Media<D>,
}

type Result<T, E> = core::result::Result<T, Error<E>>;

fn split_path(path: &str) -> (&str, &str) {
    match path.rsplit_once('/') {
        Some(("", _)) | None => ("/", path.trim_start_matches('/')),
        Some(parts) => parts,
    }
}

fn string<E>(parts: &[&str]) -> Result<String, E> {
    let mut s = String::new();
    s.try_reserve_exact(parts.iter().map(|p| p.len()).sum())
        .map_err(|_| Error::NoSpace)?;
    for p in parts {
        s.push_str(p);
    }
    Ok(s)
}

// SdFat has no clock callback in this product. Its default date is
// January 1 of the compile year, or zero for SOURCE_DATE_EPOCH=0.
fn default_time() -> crate::sd::Timestamp {
    crate::sd::Timestamp {
        year: option_env!("CRUST_CARD_YEAR")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1970),
        ..crate::sd::Timestamp::FAT_EPOCH
    }
}

impl<D: BlockWrite> Card<D> {
    pub async fn mount(device: D) -> Result<Self, D::Error> {
        let mut media = Media::new(device);
        let mut volume = Volume::mount(media.reader()).await?;
        volume.set_clock(default_time);
        let geometry = Geometry::load(&mut media).await?;
        geometry.inspect_names(&mut media, geometry.root).await?;
        let mut dir = volume.open_root();
        while let Some(item) = volume.next_entry(&mut dir).await? {
            if item.is_directory && item.name.as_str().eq_ignore_ascii_case(".crosspoint") {
                geometry
                    .inspect_names(&mut media, item.first_cluster)
                    .await?;
                break;
            }
        }
        Ok(Self {
            volume,
            slots: Vec::new(),
            directory_bytes: 0,
            geometry,
            media,
        })
    }
    pub fn format(&self) -> &'static str {
        self.geometry.format(self.directory_bytes != 0)
    }
    pub fn bytes(&self) -> u64 {
        self.geometry.bytes() - self.directory_bytes
    }
    pub async fn used(&mut self) -> Result<u64, D::Error> {
        self.geometry
            .used(&mut self.media)
            .await
            .map(|n| n.saturating_sub(self.directory_bytes))
    }
    pub async fn metadata(&mut self, id: usize) -> Result<(u32, u32), D::Error> {
        let entry = self
            .slots
            .get(id.wrapping_sub(1))
            .and_then(Option::as_ref)
            .ok_or(Error::InvalidOperation)?;
        let mut parent = self.geometry.root;
        let mut pieces = entry.path.split('/').filter(|s| !s.is_empty()).peekable();
        let mut prefix = 0;
        while let Some(name) = pieces.next() {
            let mut dir = if prefix == 0 {
                self.volume.open_root()
            } else {
                self.volume.open_dir(&entry.path[..prefix]).await?
            };
            let mut ordinal = 0;
            let item = loop {
                let item = self
                    .volume
                    .next_entry(&mut dir)
                    .await?
                    .ok_or(Error::NotFound)?;
                if item.name.as_str().eq_ignore_ascii_case(name) {
                    break item;
                }
                ordinal += 1;
            };
            if pieces.peek().is_none() {
                let stamp = self
                    .geometry
                    .modified(&mut self.media, parent, ordinal)
                    .await?;
                return Ok((item.first_cluster, stamp));
            }
            parent = item.first_cluster;
            prefix += entry.path[prefix..].find(name).ok_or(Error::NotFound)? + name.len();
        }
        Err(Error::NotFound)
    }

    pub async fn is_dir(&mut self, path: &str) -> bool {
        self.volume.open_dir(path).await.is_ok()
    }
    pub async fn exists(&mut self, path: &str) -> bool {
        self.volume.open_file(path).await.is_ok() || self.is_dir(path).await
    }
    pub async fn mkdir(&mut self, path: &str, parents: bool) -> Result<(), D::Error> {
        if parents {
            for (i, _) in path
                .match_indices('/')
                .chain(core::iter::once((path.len(), "")))
            {
                let dir = &path[..i];
                if !dir.is_empty() && !self.is_dir(dir).await {
                    self.volume.create_dir(dir).await?;
                }
            }
        } else {
            self.volume.create_dir(path).await?;
        }
        self.volume.sync().await
    }

    fn free_slot(&mut self) -> Result<usize, D::Error> {
        if let Some(i) = self.slots.iter().position(Option::is_none) {
            return Ok(i + 1);
        }
        self.slots.try_reserve(1).map_err(|_| Error::NoSpace)?;
        self.slots.push(None);
        Ok(self.slots.len())
    }
    fn entry(&self, id: usize) -> Option<&Entry> {
        self.slots.get(id.checked_sub(1)?)?.as_ref()
    }
    fn split(&mut self, id: usize) -> Result<(&mut Volume<Media<D>>, &mut Entry), D::Error> {
        let entry = self
            .slots
            .get_mut(id.wrapping_sub(1))
            .and_then(Option::as_mut)
            .ok_or(Error::InvalidOperation)?;
        Ok((&mut self.volume, entry))
    }
    pub async fn open(&mut self, path: &str, flags: u32) -> Result<usize, D::Error> {
        let path = if path == "/" {
            path
        } else {
            path.trim_end_matches('/')
        };
        if path.is_empty() {
            return Err(Error::InvalidName);
        }
        let path = string(&[path])?;
        let id = self.free_slot()?;
        let existing = if path == "/" {
            Err(Error::NotAFile)
        } else {
            self.volume.open_file(&path).await
        };
        let node = match existing {
            Err(Error::NotAFile) if flags & WRITE == 0 => {
                let start = if path == "/" {
                    self.volume.open_root()
                } else {
                    self.volume.open_dir(&path).await?
                };
                Node::Dir {
                    start,
                    current: start,
                    index: 0,
                }
            }
            result => {
                let mut file = match result {
                    Ok(_) if flags & (CREATE | EXCLUSIVE) == CREATE | EXCLUSIVE => {
                        return Err(Error::AlreadyExists);
                    }
                    Ok(file) => file,
                    Err(Error::NotFound) if flags & CREATE != 0 => {
                        self.volume.create_file(&path).await?
                    }
                    Err(e) => return Err(e),
                };
                if flags & TRUNCATE != 0 {
                    self.volume.set_len(&mut file, 0).await?;
                }
                if flags & END != 0 {
                    let end = file.size();
                    self.volume.seek(&mut file, end).await?;
                }
                Node::File {
                    file,
                    flags,
                    read_error: false,
                }
            }
        };
        self.slots[id - 1] = Some(Entry { path, node });
        Ok(id)
    }
    pub fn name(&self, id: usize) -> Option<&str> {
        self.entry(id)?.path.rsplit('/').next()
    }
    pub fn dir(&self, id: usize) -> bool {
        self.entry(id)
            .is_some_and(|e| matches!(e.node, Node::Dir { .. }))
    }
    pub fn error(&self, id: usize) -> bool {
        self.entry(id).is_none_or(|e| {
            matches!(
                e.node,
                Node::File {
                    read_error: true,
                    ..
                }
            )
        })
    }
    pub fn position(&self, id: usize) -> u64 {
        match self.entry(id).map(|e| &e.node) {
            Some(Node::Dir { index, .. }) => *index,
            Some(Node::File { file, .. }) => file.position(),
            None => 0,
        }
    }
    pub fn size(&self, id: usize) -> u64 {
        if let Some(Entry {
            node: Node::File { file, .. },
            ..
        }) = self.entry(id)
        {
            file.size()
        } else {
            0
        }
    }
    pub async fn next(&mut self, id: usize) -> Result<usize, D::Error> {
        let (volume, entry) = self.split(id)?;
        let Node::Dir { current, index, .. } = &mut entry.node else {
            return Err(Error::NotADirectory);
        };
        let Some(item) = volume.next_entry(current).await? else {
            return Ok(0);
        };
        *index += 1;
        let path = string(&[entry.path.trim_end_matches('/'), "/", item.name.as_str()])?;
        self.open(&path, 0).await
    }
    pub async fn seek(&mut self, id: usize, pos: u64) -> Result<(), D::Error> {
        let (volume, entry) = self.split(id)?;
        match &mut entry.node {
            Node::File { file, .. } => volume.seek(file, pos).await,
            Node::Dir {
                start,
                current,
                index,
            } => {
                if *index > pos {
                    *current = *start;
                    *index = 0;
                }
                while *index < pos {
                    if volume.next_entry(current).await?.is_none() {
                        return Err(Error::InvalidPosition);
                    }
                    *index += 1;
                }
                Ok(())
            }
        }
    }
    pub async fn read(&mut self, id: usize, out: &mut [u8]) -> Result<usize, D::Error> {
        let (volume, entry) = self.split(id)?;
        let Node::File {
            file, read_error, ..
        } = &mut entry.node
        else {
            return Err(Error::NotAFile);
        };
        let result = volume.read_file(file, out).await;
        *read_error |= result.is_err();
        result
    }
    pub async fn write(&mut self, id: usize, data: &[u8]) -> Result<usize, D::Error> {
        let (volume, entry) = self.split(id)?;
        let Node::File { file, flags, .. } = &mut entry.node else {
            return Err(Error::NotAFile);
        };
        if *flags & WRITE == 0 {
            return Err(Error::InvalidOperation);
        }
        if *flags & APPEND != 0 {
            volume.seek(file, file.size()).await?;
        }
        volume.write_file(file, data).await
    }
    pub async fn truncate(&mut self, id: usize, len: u64) -> Result<(), D::Error> {
        let (volume, entry) = self.split(id)?;
        let Node::File { file, flags, .. } = &mut entry.node else {
            return Err(Error::NotAFile);
        };
        if *flags & WRITE == 0 {
            return Err(Error::InvalidOperation);
        }
        volume.set_len(file, len).await
    }
    pub async fn flush(&mut self, id: usize) -> Result<(), D::Error> {
        let (volume, entry) = self.split(id)?;
        if let Node::File { file, flags, .. } = &mut entry.node
            && *flags & WRITE != 0
        {
            volume.flush_file(file).await?;
            volume.sync().await?;
        }
        Ok(())
    }
    pub async fn close(&mut self, id: usize) -> Result<(), D::Error> {
        let result = self.flush(id).await;
        if let Some(slot) = self.slots.get_mut(id.wrapping_sub(1)) {
            *slot = None;
        }
        result
    }
    /// Finish every writer, even if an earlier flush failed. No new file
    /// operation can enter once the hardware task takes the card for sleep.
    pub async fn shutdown(mut self) -> Result<(), D::Error> {
        let mut result = Ok(());
        for id in 1..=self.slots.len() {
            if self.slots[id - 1].is_some() {
                result = result.and(self.close(id).await);
            }
        }
        result.and(self.volume.sync().await)
    }
    pub async fn remove(&mut self, path: &str, dir: bool) -> Result<(), D::Error> {
        if dir {
            self.volume.remove_dir(path).await?;
        } else {
            self.volume.remove_file(path).await?;
        }
        self.volume.sync().await
    }
    pub async fn rename(&mut self, path: &str, to: &str) -> Result<(), D::Error> {
        self.volume.rename(path, to).await?;
        self.volume.sync().await
    }
    pub async fn rename_handle(&mut self, id: usize, to: &str) -> Result<(), D::Error> {
        let path = string(&[&self.entry(id).ok_or(Error::InvalidOperation)?.path])?;
        self.flush(id).await?;
        self.rename(&path, to).await?;
        self.slots[id - 1] = None;
        Ok(())
    }
    // SdFat finds the first name in directory order. On a damaged card a
    // rename of that entry can make another file visible at the old path.
    async fn multiple(&mut self, path: &str) -> Result<bool, D::Error> {
        let (parent, name) = split_path(path);
        let mut dir = if parent == "/" {
            self.volume.open_root()
        } else {
            self.volume.open_dir(parent).await?
        };
        let mut first = None;
        let mut multiple = false;
        while let Some(item) = self.volume.next_entry(&mut dir).await? {
            if !item.name.as_str().eq_ignore_ascii_case(name) {
                continue;
            }
            if let Some(cluster) = first {
                if cluster >= 2 && cluster == item.first_cluster {
                    return Err(Error::InvalidCluster);
                }
                multiple = true;
            } else {
                first = Some(item.first_cluster);
            }
        }
        Ok(multiple)
    }

    async fn prepare(&mut self, temp: &str, path: &str, backup: &str) -> Result<bool, D::Error> {
        if temp.eq_ignore_ascii_case(path) || temp.eq_ignore_ascii_case(backup) {
            return Err(Error::InvalidOperation);
        }
        let multiple = self.multiple(path).await?;
        if self.exists(backup).await {
            if multiple {
                self.restore_first(backup, path).await?;
            } else {
                self.recover(path, backup).await?;
            }
        }
        Ok(multiple)
    }

    async fn recover(&mut self, path: &str, backup: &str) -> Result<(), D::Error> {
        if self.exists(backup).await {
            if self.exists(path).await {
                self.remove(path, false).await?;
            }
            self.rename(backup, path).await?;
        }
        Ok(())
    }
    pub async fn replace(&mut self, temp: &str, path: &str) -> Result<(), D::Error> {
        let backup = string(&[path, ".bak"])?;
        let multiple = self.prepare(temp, path, &backup).await?;
        self.publish(temp, path, &backup, multiple).await
    }

    async fn publish(
        &mut self,
        temp: &str,
        path: &str,
        backup: &str,
        multiple: bool,
    ) -> Result<(), D::Error> {
        if multiple {
            return self.replace_first(temp, path, backup).await;
        }
        let previous = self.exists(path).await;
        if previous {
            self.rename(path, backup).await?;
        }
        if let Err(error) = self.rename(temp, path).await {
            // We did not publish. Never unlink a file at the destination.
            // Volume::rename refuses to overwrite an existing entry.
            if previous {
                self.rename(backup, path).await?;
            }
            return Err(error);
        }
        if previous && let Err(error) = self.remove(backup, false).await {
            self.recover(path, backup).await?;
            return Err(error);
        }
        Ok(())
    }

    pub async fn atomic(&mut self, path: &str, bytes: &[u8]) -> Result<(), D::Error> {
        let temp = string(&[path, ".tmp"])?;
        let backup = string(&[path, ".bak"])?;
        let multiple = self.prepare(&temp, path, &backup).await?;
        let id = self.open(&temp, CREATE | TRUNCATE | WRITE).await?;
        let full = self.write(id, bytes).await.is_ok_and(|n| n == bytes.len());
        let closed = self.close(id).await.is_ok();
        if full && closed && self.publish(&temp, path, &backup, multiple).await.is_ok() {
            return Ok(());
        }
        let _ = self.remove(&temp, false).await;
        Err(Error::InvalidOperation)
    }
}

#[cfg(any(feature = "preview", not(target_os = "none")))]
impl<D: BlockWrite> Card<D> {
    /// Hold the only surviving reference through the normal close and sync.
    /// No raw media escapes when shutdown fails or another cursor remains.
    pub async fn unmount(self) -> Result<D, D::Error> {
        let media = self.media.reader();
        self.shutdown().await?;
        media.release().ok_or(Error::InvalidOperation)
    }
}
