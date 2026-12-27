// SAFETY(unsafe_code): J5I 51ac1e18b reference parser. The driver keeps the frozen canvas banks and file live for both passes.
//! A one-sector read window feeds the shared offset-based JSON reader.
//! Two passes size and fill the final arena. No JSON views escape the open file.
use super::*;
use crate::json::*;
const INVALID: &CStr = c"Invalid manifest";
const MEMORY: &CStr = c"Out of memory";
type Result<T> = core::result::Result<T, &'static CStr>;
#[derive(Default, Copy, Clone)]
#[repr(C)]
pub(super) struct Family {
    pub name: u32,
    description: u32,
    pub start: u32,
    pub count: u32,
    total: u32,
    mask: u32,
    pub installed: bool,
    pub update: bool,
}
#[repr(C)]
#[derive(Default, Copy, Clone)]
pub(super) struct File {
    pub name: u32,
    pub size: u32,
    pub crc: u32,
}
#[repr(C)]
#[derive(Default, Clone, Copy)]
pub(super) struct Loan {
    strings: *mut u8,
    pub files: *mut File,
    groups: *mut u32,
    pub families: *mut Family,
}
impl Loan {
    pub unsafe fn name(&self, offset: u32) -> &CStr {
        CStr::from_ptr(self.strings.add(offset as usize).cast())
    }
}
#[derive(Default)]
pub(super) struct Catalog {
    pub base: Text,
    pub url: Text,
    pub loan: Loan,
    pub count: usize,
    pub groups: usize,
}
extern "C" {
    fn xp_update_open_manifest(file: Raw, reader: Raw, source: *mut Source) -> bool;
    pub(super) fn xp_update_close_manifest(file: Raw, reader: Raw);
    fn xp_update_allocate(
        c: Raw,
        bytes: usize,
        files: usize,
        groups: usize,
        families: usize,
        loan: *mut Loan,
    ) -> bool;
}
struct Doc<'a>(Reader<'a>);
impl Doc<'_> {
    fn field(&self, obj: Span, name: &[u8]) -> Result<Span> {
        let mut s = Span::default();
        member(&self.0, obj, name, &mut s)
            .then_some(s)
            .ok_or(INVALID)
    }
    fn next(&self, array: Span, cursor: &mut usize) -> Result<Option<Span>> {
        let mut s = Span::default();
        if !element(&self.0, array, cursor, &mut s) {
            return Err(INVALID);
        }
        Ok((s.kind != 0).then_some(s))
    }
    fn string(&self, s: Span, out: &mut [u8]) -> Result<usize> {
        let mut n = 0;
        cstring(&self.0, s, Some(out), &mut n)
            .then_some(n)
            .ok_or(INVALID)
    }
    fn len(&self, s: Span) -> Result<usize> {
        let mut len = 0;
        cstring(&self.0, s, None, &mut len)
            .then_some(len)
            .ok_or(INVALID)
    }
    fn number(&self, s: Span) -> Option<u32> {
        let mut n = 0;
        uint32(&self.0, s, &mut n).then_some(n)
    }
    #[inline(never)]
    unsafe fn parse(&self, c: Raw, cat: &mut Catalog) -> Result<()> {
        let mut root = Span::default();
        if !document(&self.0, 10, &mut root) {
            return Err(INVALID);
        }
        if self.number(self.field(root, b"version")?) != Some(1) {
            return Err(c"Unsupported manifest version");
        }
        let url = self.field(root, b"baseUrl")?;
        let n = self.len(url)?;
        let mut copied = false;
        cat.base =
            Text::read(n, |dst| copied = self.string(url, dst).is_ok()).map_err(|_| MEMORY)?;
        if !copied {
            return Err(INVALID);
        }
        let groups = self.field(root, b"scriptGroups")?;
        let families = self.field(root, b"families")?;
        let mut bytes = 1usize;
        let mut count = |s| -> Result<()> {
            bytes = bytes
                .checked_add(self.len(s)?)
                .and_then(|n| n.checked_add(1))
                .ok_or(MEMORY)?;
            Ok(())
        };
        let mut tags = [0; 32];
        let mut i = 0;
        for off in &mut tags {
            let Some(group) = self.next(groups, &mut i)? else {
                break;
            };
            let tag = self.field(group, b"tag")?;
            *off = tag.begin;
            let label = self.field(group, b"label")?;
            if self.len(tag)? == 0 || self.len(label)? == 0 {
                return Err(INVALID);
            }
            count(label)?;
            cat.groups += 1;
        }
        let mut files = 0;
        i = 0;
        while let Some(f) = self.next(families, &mut i)? {
            count(self.field(f, b"name")?)?;
            count(self.field(f, b"description")?)?;
            let array = self.field(f, b"files")?;
            let mut j = 0;
            while let Some(v) = self.next(array, &mut j)? {
                count(self.field(v, b"name")?)?;
                files += 1
            }
            cat.count += 1
        }
        if !xp_update_allocate(c, bytes, files, cat.groups, cat.count, &mut cat.loan) {
            return Err(MEMORY);
        }
        let loan = cat.loan;
        let arena = core::slice::from_raw_parts_mut(loan.strings, bytes);
        arena[0] = 0;
        let mut used = 1;
        let mut intern = |s| -> Result<u32> {
            let len = self.string(s, arena.get_mut(used..bytes - 1).ok_or(INVALID)?)?;
            if len == 0 {
                return Ok(0);
            }
            let start = used;
            used += len;
            if used >= bytes {
                return Err(INVALID);
            }
            arena[used] = 0;
            used += 1;
            Ok(start as u32)
        };
        i = 0;
        for k in 0..cat.groups {
            let g = self.next(groups, &mut i)?.ok_or(INVALID)?;
            loan.groups.add(k).write(intern(self.field(g, b"label")?)?);
        }
        i = 0;
        let mut at = 0;
        let mut families_seen = 0;
        while let Some(entry) = self.next(families, &mut i)? {
            if families_seen == cat.count {
                return Err(INVALID);
            }
            let mut f = Family {
                name: intern(self.field(entry, b"name")?)?,
                description: intern(self.field(entry, b"description")?)?,
                start: at as u32,
                ..Default::default()
            };
            let scripts = self.field(entry, b"scripts")?;
            let mut j = 0;
            while let Some(script) = self.next(scripts, &mut j)? {
                for (k, &begin) in tags[..cat.groups].iter().enumerate() {
                    let mut same = false;
                    if !text_equal(
                        &self.0,
                        script,
                        Span {
                            begin,
                            end: self.0.size(),
                            kind: 3,
                        },
                        &mut same,
                    ) {
                        return Err(INVALID);
                    }
                    if same {
                        f.mask |= 1 << k;
                        break;
                    }
                }
            }
            let array = self.field(entry, b"files")?;
            j = 0;
            while let Some(file) = self.next(array, &mut j)? {
                let name = intern(self.field(file, b"name")?)?;
                let size = self.number(self.field(file, b"size")?).unwrap_or(0);
                let crc = self.number(self.field(file, b"crc32")?).ok_or(INVALID)?;
                if at >= files {
                    return Err(INVALID);
                }
                loan.files.add(at).write(File { name, size, crc });
                at += 1;
                f.total = f.total.wrapping_add(size);
                f.count += 1;
            }
            loan.families.add(families_seen).write(f);
            families_seen += 1;
        }
        if at != files || families_seen != cat.count {
            return Err(INVALID);
        }
        Ok(())
    }
}
impl Screen {
    #[inline(never)]
    pub(super) unsafe fn read_manifest(&self, cat: &mut Catalog) -> Result<()> {
        let mut f = MaybeUninit::<[u64; 4]>::uninit();
        let file = f.as_mut_ptr().cast();
        let mut r = MaybeUninit::<[u64; 8]>::uninit();
        let reader = r.as_mut_ptr().cast();
        let mut source = MaybeUninit::uninit();
        let result = if xp_update_open_manifest(file, reader, source.as_mut_ptr()) {
            let result = {
                let doc = Doc(source.assume_init_ref().reader());
                let _guard = self.lock();
                doc.parse(self.canvas, cat)
            };
            xp_update_close_manifest(file, reader);
            result
        } else {
            xp_update_close_manifest(file, ptr::null_mut());
            Err(c"Failed to read font list")
        };
        super::jobs::xp_update_end_probe(file);
        result.map_err(|msg| {
            if msg == INVALID {
                self.translate(STR_INVALID_FONT_MANIFEST)
            } else if msg == MEMORY {
                self.translate(STR_MEMORY_ERROR)
            } else {
                msg
            }
        })
    }
}
