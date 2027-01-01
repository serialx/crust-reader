//! One spare sector, the IDF FREEING protocol, and append-before-retire.
//! Nothing here allocates. A failed write discards this view of the flash.
//! The next operation scans it again, just as after a reboot.
use crate::{Error, Result, format::*};
use embedded_storage::nor_flash::MultiwriteNorFlash;

// partitions.csv and partitions_picco.csv both reserve a spare page
// inside NVS. Keep the smaller stack frame for the dual-slot readers.
pub(super) const PAGES: usize = if cfg!(feature = "picco-nvs") { 12 } else { 5 };

/// For the dedicated hardware test only. Remove the temporary namespace too.
/// A collision or insufficient tail space must leave the live store alone.
#[cfg(feature = "sector-test")]
pub fn test_entry(mut flash: impl MultiwriteNorFlash) -> Result<()> {
    const NAME: &[u8] = b"flash_probe";
    const KEY: &[u8] = b"roundtrip";
    let mut db = Store::open(&mut flash)?;
    if db.namespace(NAME, false)?.is_some() {
        return Err(Error::AlreadySet);
    }
    if db.count == 0
        || db.pages[db.count - 1].state != ACTIVE
        || db.pages[db.count - 1].end > SLOTS - 2
    {
        return Err(Error::Full);
    }
    db.set(NAME, KEY, U8, &[0xa5])?;
    let mut db = Store::open(&mut flash)?;
    let mut byte = [0];
    if db.get(NAME, KEY, U8, &mut byte)? != Some(1) || byte != [0xa5] {
        return Err(Error::Verify);
    }
    db.remove(NAME, KEY)?;
    let ns = db.find(0, NAME, 255)?.ok_or(Error::Verify)?;
    db.retire(ns)?;
    if Store::open(flash)?.namespace(NAME, false)?.is_some() {
        return Err(Error::Verify);
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct Record {
    page: usize,
    index: usize,
    item: Item,
}

#[derive(Default)]
struct Cursor {
    page: usize,
    index: usize,
}

impl Cursor {
    // Page order is sequence order. Payload rows are never examined as keys.
    fn next<F: MultiwriteNorFlash>(&mut self, db: &mut Store<F>) -> Result<Option<Record>> {
        while self.page < db.count {
            let page = &db.pages[self.page];
            if self.index >= page.end {
                self.page += 1;
                self.index = 0;
                continue;
            }
            let index = self.index;
            if page.status(index) != WRITTEN {
                self.index += 1;
                continue;
            }
            let item = Item(read(&mut db.flash, page.address(index))?);
            if !item.valid_at(index) {
                return Err(Error::Corrupt);
            }
            self.index += item.span();
            return Ok(Some(Record {
                page: self.page,
                index,
                item,
            }));
        }
        Ok(None)
    }
}

fn read<F: MultiwriteNorFlash>(flash: &mut F, address: u32) -> Result<Row> {
    let mut row = [0; 32];
    flash.read(address, &mut row).map_err(|_| Error::Flash)?;
    Ok(row)
}

pub(super) struct Store<F> {
    flash: F,
    pages: [Page; PAGES],
    count: usize,
}

impl<F: MultiwriteNorFlash> Store<F> {
    pub fn open(mut flash: F) -> Result<Self> {
        if flash.capacity() != PAGES * SECTOR as usize
            || F::ERASE_SIZE != SECTOR as usize
            || !32usize.is_multiple_of(F::READ_SIZE)
            || !4usize.is_multiple_of(F::WRITE_SIZE)
        {
            return Err(Error::Layout);
        }
        let mut pages = [Page::BLANK; PAGES];
        for (i, page) in pages.iter_mut().enumerate() {
            let base = i as u32 * SECTOR;
            *page = Page::parse(base, read(&mut flash, base)?, read(&mut flash, base + 32)?)?;
        }
        pages.sort_unstable_by_key(|p| (p.state == FREE, p.seq));
        let count = pages.iter().take_while(|p| p.state != FREE).count();
        let mut db = Self {
            flash,
            pages,
            count,
        };
        if let Some(source) = pages.iter().position(|p| p.state == FREEING) {
            // IDF discards the partial destination and copies the source afresh.
            if pages[count - 1].state == ACTIVE {
                db.count -= 1;
            }
            db.move_page(source)?;
        }
        if db.count == PAGES {
            return Err(Error::Full);
        }
        db.recover()?;
        Ok(db)
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<()> {
        self.flash.write(address, data).map_err(|_| Error::Flash)
    }

    fn mark(&mut self, p: usize, start: usize, end: usize, state: u8) -> Result<()> {
        let page = &mut self.pages[p];
        for i in start..end {
            page.bits[i / 4] &= !((3 ^ state) << (i % 4 * 2));
        }
        page.end = page.end.max(end);
        let first = start / 16 * 4;
        let last = end.div_ceil(16) * 4;
        self.flash
            .write(page.base + 32 + first as u32, &page.bits[first..last])
            .map_err(|_| Error::Flash)
    }

    fn retire(&mut self, record: Record) -> Result<()> {
        self.mark(
            record.page,
            record.index,
            record.index + record.item.span(),
            ERASED,
        )
    }

    fn recover(&mut self) -> Result<()> {
        // The payload can have reached flash before the corresponding bitmap.
        // Consume the entire interrupted span, even if the first data word is FF.
        for p in 0..self.count {
            let mut i = 0;
            while i < self.pages[p].end {
                let page = &self.pages[p];
                match page.status(i) {
                    ERASED => {
                        i += 1;
                        continue;
                    }
                    WRITTEN => {}
                    _ => {
                        self.mark(p, i, i + 1, ERASED)?;
                        i += 1;
                        continue;
                    }
                }
                let item = Item(read(&mut self.flash, page.address(i))?);
                if !item.valid_at(i) {
                    self.mark(p, i, i + 1, ERASED)?;
                    i += 1;
                    continue;
                }
                let end = i + item.span();
                if (i + 1..end).any(|j| page.status(j) != WRITTEN) {
                    self.mark(p, i, end, ERASED)?;
                }
                i = end;
            }
            if self.pages[p].state == ACTIVE
                && i < SLOTS
                && read(&mut self.flash, self.pages[p].address(i))? != [0xff; 32]
            {
                self.mark(p, i, i + 1, ERASED)?;
            }
        }
        // A reset between publishing a replacement and removing its predecessor
        // can duplicate only the last key. Resolve that before a move could
        // reorder the two. Never treat a new chunk alone as a committed blob.
        let mut scan = Cursor::default();
        let mut last = None;
        while let Some(r) = scan.next(self)? {
            last = Some(r.item);
        }
        if let Some(item) = last.filter(|i| i.kind() != DATA) {
            self.prune(item.ns(), item.key())?;
        }
        let mut scan = Cursor::default();
        while let Some(r) = scan.next(self)? {
            let item = r.item;
            if item.kind() != DATA {
                continue;
            }
            let index = self.find(item.ns(), item.key(), 255)?;
            if !index.is_some_and(|idx| {
                let meta = idx.item.0;
                meta[1] == INDEX && item.chunk().wrapping_sub(meta[29]) < meta[28]
            }) {
                self.retire(r)?;
            }
        }
        Ok(())
    }

    fn find(&mut self, ns: u8, key: &[u8], chunk: u8) -> Result<Option<Record>> {
        let mut cursor = Cursor::default();
        let mut found = None;
        while let Some(r) = cursor.next(self)? {
            if r.item.ns() == ns && r.item.chunk() == chunk && r.item.key() == key {
                found = Some(r);
            }
        }
        Ok(found)
    }

    fn prune(&mut self, ns: u8, key: &[u8]) -> Result<()> {
        let mut previous = None;
        let mut cursor = Cursor::default();
        while let Some(r) = cursor.next(self)? {
            if r.item.ns() == ns
                && r.item.key() == key
                && r.item.kind() != DATA
                && let Some(old) = previous.replace(r)
            {
                self.retire(old)?;
            }
        }
        Ok(())
    }

    fn activate(&mut self) -> Result<usize> {
        if self.count == PAGES {
            return Err(Error::Full);
        }
        let seq = if self.count == 0 {
            0
        } else {
            self.pages[self.count - 1]
                .seq
                .checked_add(1)
                .ok_or(Error::Full)?
        };
        let p = self.count;
        let base = self.pages[p].base;
        self.flash
            .erase(base, base + SECTOR)
            .map_err(|_| Error::Flash)?;
        self.write(base, &Page::header(seq))?;
        self.pages[p] = Page {
            base,
            seq,
            state: ACTIVE,
            ..Page::BLANK
        };
        self.count += 1;
        Ok(p)
    }

    fn move_page(&mut self, source: usize) -> Result<()> {
        let old = self.pages[source];
        if old.state != FREEING {
            self.write(old.base, &FREEING.to_le_bytes())?;
        }
        let dest = self.activate()?;
        let mut next = 0;
        let mut end = 0;
        let mut data_tail = false;
        for i in 0..old.end {
            if old.status(i) == WRITTEN {
                let row = read(&mut self.flash, old.address(i))?;
                if i >= end {
                    let item = Item(row);
                    end = i + item.span();
                    data_tail = item.kind() == DATA;
                }
                self.write(self.pages[dest].address(next), &row)?;
                next += 1;
            }
        }
        if next > 0 {
            self.mark(dest, 0, next, WRITTEN)?;
            // A collection can run between appending the replacement chunk
            // and its index. Keep its trailing erased row (see append_rows)
            // before destroying the source, even if all other gaps closed.
            if data_tail && end < old.end && old.status(end) == ERASED {
                self.mark(dest, next, next + 1, ERASED)?;
                self.fill_erased(dest, next)?;
            }
        }
        self.flash
            .erase(old.base, old.base + SECTOR)
            .map_err(|_| Error::Flash)?;
        self.pages[source..=dest].rotate_left(1);
        self.pages[dest] = Page {
            base: old.base,
            ..Page::BLANK
        };
        self.count -= 1;
        Ok(())
    }

    fn room(&mut self, slots: usize) -> Result<usize> {
        if let Some(p) = self.count.checked_sub(1)
            && self.pages[p].state == ACTIVE
        {
            if self.pages[p].end + slots <= SLOTS {
                return Ok(p);
            }
            self.write(self.pages[p].base, &FULL.to_le_bytes())?;
            self.pages[p].state = FULL;
        }
        if self.count + 1 < PAGES {
            return self.activate();
        }
        let p = (0..self.count)
            .min_by_key(|&i| self.pages[i].used())
            .ok_or(Error::Full)?;
        if self.pages[p].used() + slots > SLOTS {
            return Err(Error::Full);
        }
        self.move_page(p)?;
        let dest = self.count - 1;
        if self.pages[dest].end + slots > SLOTS {
            return Err(Error::Full);
        }
        Ok(dest)
    }

    fn append(&mut self, item: Item, payload: &[u8]) -> Result<()> {
        self.append_rows(item, payload, false)
    }

    // A retired row has consumed space. Give partition tools a one-row
    // span and no key or payload. The bitmap already says ERASED.
    fn fill_erased(&mut self, p: usize, index: usize) -> Result<()> {
        let mut row = [0; 32];
        row[2] = 1;
        self.write(self.pages[p].address(index), &row)
    }

    // IDF nvs_page.cpp:734–746 searches for a duplicate of the last item
    // with CHUNK_ANY. If that item is a replacement DATA chunk it can remove
    // the still-committed generation before its new index exists. End such
    // appends with an erased row, in the same bitmap word as the last bit
    // published. IDF skips this row and page collection reclaims it.
    fn append_rows(&mut self, item: Item, payload: &[u8], guard: bool) -> Result<()> {
        let p = self.room(item.span() + usize::from(guard))?;
        let start = self.pages[p].end;
        if guard && (start + item.span()).is_multiple_of(16) {
            // Advance one row so both states fit one 32-bit program. The
            // last such boundary in the 126-row page is at row 112.
            self.mark(p, start, start + 1, ERASED)?;
            self.fill_erased(p, start)?;
        }
        let page = self.pages[p];
        let first = page.end;
        let end = first + item.span();
        self.write(page.address(first), &item.0)?;
        if item.span() > 1 {
            self.mark(p, first, first + 1, WRITTEN)?;
        }
        for (n, bytes) in payload.chunks(32).enumerate() {
            let mut row = [0xff; 32];
            row[..bytes.len()].copy_from_slice(bytes);
            self.write(page.address(first + 1 + n), &row)?;
        }
        if guard {
            self.pages[p].bits[end / 4] &= !(3 << (end % 4 * 2));
            self.pages[p].end = end + 1;
        }
        self.mark(p, first + usize::from(item.span() > 1), end, WRITTEN)?;
        if guard {
            self.fill_erased(p, end)?;
        }
        Ok(())
    }

    fn namespace(&mut self, name: &[u8], create: bool) -> Result<Option<u8>> {
        let mut used = [0u8; 32];
        let mut cursor = Cursor::default();
        while let Some(r) = cursor.next(self)? {
            if r.item.ns() != 0 || r.item.kind() != U8 {
                continue;
            }
            let id = r.item.0[24];
            if matches!(id, 0 | 255) {
                return Err(Error::Corrupt);
            }
            if r.item.key() == name {
                return Ok(Some(id));
            }
            used[id as usize / 8] |= 1 << (id % 8);
        }
        if !create {
            return Ok(None);
        }
        let id = (1u8..255)
            .find(|&n| used[n as usize / 8] & (1 << (n % 8)) == 0)
            .ok_or(Error::Full)?;
        self.append(Item::new(0, name, U8, 255, &[id])?, &[])?;
        Ok(Some(id))
    }

    fn payload(&mut self, record: Record, out: &mut [u8]) -> Result<usize> {
        let item = record.item;
        let len = item.len();
        if len > out.len() {
            return Err(Error::Length);
        }
        let base = self.pages[record.page].address(record.index + 1);
        for (n, dst) in out[..len].chunks_mut(32).enumerate() {
            let row = read(&mut self.flash, base + n as u32 * 32)?;
            dst.copy_from_slice(&row[..dst.len()]);
        }
        if crc(&out[..len]) != word(&item.0[28..]) {
            return Err(Error::Corrupt);
        }
        Ok(len)
    }

    pub fn get(
        &mut self,
        name: &[u8],
        key: &[u8],
        kind: u8,
        out: &mut [u8],
    ) -> Result<Option<usize>> {
        let Some(ns) = self.namespace(name, false)? else {
            return Ok(None);
        };
        let Some(r) = self.find(ns, key, 255)? else {
            return Ok(None);
        };
        let item = r.item;
        if item.kind() != kind && !(kind == INDEX && item.kind() == LEGACY) {
            return Err(Error::WrongType);
        }
        let len = item.len();
        if len > out.len() {
            return Err(Error::Length);
        }
        match item.kind() {
            INDEX => {
                let mut offset = 0;
                for n in 0..item.0[28] {
                    let part = self.find(ns, key, item.0[29] + n)?.ok_or(Error::Corrupt)?;
                    if part.item.kind() != DATA {
                        return Err(Error::Corrupt);
                    }
                    offset += self.payload(part, &mut out[offset..len])?;
                }
                if offset != len {
                    return Err(Error::Corrupt);
                }
            }
            LEGACY | STRING => {
                self.payload(r, out)?;
            }
            _ => {
                if width(kind).is_none() {
                    return Err(Error::WrongType);
                }
                out[..len].copy_from_slice(&item.0[24..24 + len]);
            }
        }
        Ok(Some(len))
    }

    pub fn set(&mut self, name: &[u8], key: &[u8], kind: u8, bytes: &[u8]) -> Result<()> {
        let ns = self.namespace(name, true)?.ok_or(Error::Full)?;
        let old = self.find(ns, key, 255)?.map(|r| r.item);
        if let Some(item) = old {
            if item.kind() != kind && !(kind == INDEX && item.kind() == LEGACY) {
                return Err(Error::WrongType);
            }
            if kind != INDEX
                && width(kind) == Some(bytes.len())
                && &item.0[24..24 + bytes.len()] == bytes
            {
                return Ok(());
            }
        }
        if kind == INDEX {
            let start = if old.is_some_and(|i| i.kind() == INDEX && i.0[29] == 0) {
                128
            } else {
                0
            };
            let mut rest = bytes;
            let mut chunks = 0;
            loop {
                let guard = chunks > 0 || old.is_some_and(|item| item.kind() == INDEX);
                let overhead = 1 + usize::from(guard);
                let p = self.room(overhead + usize::from(!rest.is_empty()))?;
                let take = rest.len().min((SLOTS - self.pages[p].end - overhead) * 32);
                let (part, tail) = rest.split_at(take);
                self.append_rows(Item::new(ns, key, DATA, start + chunks, part)?, part, guard)?;
                chunks += 1;
                rest = tail;
                if rest.is_empty() {
                    break;
                }
            }
            let mut index = [0xff; 8];
            index[..4].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
            index[4] = chunks;
            index[5] = start;
            self.append(Item::new(ns, key, INDEX, 255, &index)?, &[])?;
        } else {
            let payload = if width(kind).is_some() {
                &[][..]
            } else {
                bytes
            };
            self.append(Item::new(ns, key, kind, 255, bytes)?, payload)?;
        }
        self.prune(ns, key)?;
        if old.is_some_and(|i| i.kind() == INDEX) {
            self.recover()?;
        }
        Ok(())
    }

    pub fn remove(&mut self, name: &[u8], key: &[u8]) -> Result<()> {
        if let Some(ns) = self.namespace(name, false)?
            && let Some(r) = self.find(ns, key, 255)?
        {
            self.retire(r)?;
            if r.item.kind() == INDEX {
                self.recover()?;
            }
        }
        Ok(())
    }
}
