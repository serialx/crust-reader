//! The browser and startup stores share the schema and mutation policy.
//! Only browser visits use the fallible Rust decoding scratch.
use super::*;
use core::mem::MaybeUninit;

pub const PATH: &core::ffi::CStr = c"/.crosspoint/opds.json";
#[cfg(test)]
pub type Server<'a> = [&'a [u8]; 8];

// The two loans disallow row replacement while reading a name or copying
// the eight fields into the editor. The scratch row is addressed by SIZE_MAX.
pub trait Vector {
    /// The schema and file of this vector. OPDS servers by default; the
    /// browser's token vector shares the row bridge.
    fn kind(&self) -> StoreKind {
        StoreKind::Opds
    }
    fn count(&self) -> usize;
    fn field(&self, row: usize, field: usize) -> &[u8];
    fn set(&mut self, row: usize, field: usize, text: &[u8]);
    fn clear(&mut self);
    fn reserve(&mut self, n: usize);
    fn reset(&mut self);
    fn append(&mut self);
    fn erase(&mut self, index: usize);
    fn diagnostic(&mut self, event: u32, count: usize);

    #[cfg(test)]
    fn server(&self, index: usize) -> Option<Server<'_>> {
        xp_store_index_action(self.count(), index, false)
            .then(|| core::array::from_fn(|i| self.field(index, i)))
    }
}

// The device lends its key and its existing mbedTLS scratch for a field.
// Do not call ObfuscationUtils, which enters Rust for the transform.
pub trait Codec {
    fn refused(&self) -> bool {
        false
    }
    fn key(&self) -> [u8; 6];
    fn base64_decode(&mut self, encoded: &[u8]) -> Option<&mut [u8]>;
    fn encode(&mut self, plain: &[u8]) -> Option<&[u8]>;
}

pub trait File {
    fn decoded(&mut self, _valid: bool) {}
    fn writable(&self) -> bool {
        true
    }
    fn lock(&mut self, acquire: bool);
    fn exists(&self) -> bool;
    fn read(&mut self) -> &[u8];
    fn begin_output(&mut self);
    fn append(&mut self, bytes: &[u8]) -> bool;
    fn mkdir(&mut self);
    fn write(&mut self) -> bool;
    fn close(&mut self);
    fn failed_resave(&mut self);
}

pub(super) fn span(bytes: &[u8]) -> Bytes {
    Bytes {
        data: bytes.as_ptr(),
        len: bytes.len(),
    }
}

pub(crate) unsafe fn slice<'a>(bytes: Bytes) -> &'a [u8] {
    if bytes.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(bytes.data, bytes.len)
    }
}

struct Visit<'a, V, C> {
    vector: &'a mut V,
    codec: &'a mut C,
}
impl<V: Vector, C: Codec> Rows for Visit<'_, V, C> {
    fn count(&self) -> usize {
        self.vector.count()
    }
    fn get(&self, i: usize, f: u32) -> &[u8] {
        self.vector.field(i, f as usize)
    }
    fn set(&mut self, i: usize, f: u32, b: &[u8]) {
        self.vector.set(i, f as usize, b)
    }
    fn clear(&mut self) {
        self.vector.clear()
    }
    fn reserve(&mut self, n: usize) {
        self.vector.reserve(n)
    }
    fn reset(&mut self) {
        self.vector.reset()
    }
    fn append(&mut self) {
        self.vector.append()
    }
    fn erase(&mut self, i: usize) {
        self.vector.erase(i)
    }
    fn loaded(&mut self, resave: bool) {
        self.vector
            .diagnostic(RowEvent::Loaded as u32, self.vector.count());
        if resave {
            self.vector.diagnostic(RowEvent::Resave as u32, 0)
        }
    }
    fn decode(&mut self, f: u32, input: &[u8], _: usize) -> bool {
        let input = input.split(|&x| x == 0).next().unwrap_or_default();
        let decoded = if input.is_empty() {
            None
        } else {
            let key = self.codec.key();
            self.codec.base64_decode(input).map(|data| {
                transform(data, &key);
                &*data
            })
        };
        self.vector
            .set(usize::MAX, f as usize, decoded.unwrap_or_default());
        decoded.is_some()
    }
    fn encoded(&mut self, i: usize, f: u32) -> Bytes {
        let value = self.vector.field(i, f as usize);
        if value.is_empty() {
            return span(&[]);
        }
        self.codec
            .encode(value)
            .filter(|s| !s.is_empty())
            .map(span)
            .unwrap_or(Bytes {
                data: ptr::null(),
                len: usize::MAX,
            })
    }
}

pub struct Store<V, C, F> {
    pub vector: V,
    pub codec: C,
    pub file: F,
}

unsafe extern "C" fn append<F: File>(p: *mut c_void, data: *const u8, len: usize) -> bool {
    (*p.cast::<F>()).append(slice(Bytes { data, len }))
}

impl<V: Vector, C: Codec, F: File> Store<V, C, F> {
    fn read(&mut self) -> Option<bool> {
        if !self.file.exists() {
            return None;
        }
        let raw = self.file.read();
        if raw.is_empty() {
            return None;
        }
        let mut storage = MaybeUninit::uninit();
        let mut json = MaybeUninit::uninit();
        let mut rows = Visit {
            vector: &mut self.vector,
            codec: &mut self.codec,
        };
        let kind = rows.vector.kind();
        // SAFETY: input remains stationary through close.
        let resave = unsafe {
            if wire::xp_store_input(
                storage.as_mut_ptr(),
                kind.path().as_ptr(),
                span(raw),
                json.as_mut_ptr(),
            ) != 0
            {
                return None;
            }
            let resave = xp_store_rows_load(kind, json.assume_init_ref(), &mut rows);
            wire::xp_store_input_close(storage.as_mut_ptr());
            resave
        };
        // Never publish a partial row or let legacy fields trigger a rewrite.
        let valid = !self.codec.refused();
        self.file.decoded(valid);
        if !valid {
            self.vector.clear();
        }
        valid.then_some(resave)
    }
    pub fn reload(&mut self) -> bool {
        self.file.lock(true);
        let result = self.read();
        self.file.close();
        self.file.lock(false);
        if result == Some(true) && !self.save() {
            self.file.failed_resave()
        }
        result.is_some()
    }
    fn save(&mut self) -> bool {
        let file = &mut self.file;
        file.lock(true);
        if !file.writable() {
            file.close();
            file.lock(false);
            return false;
        }
        file.begin_output();
        let mut storage = MaybeUninit::uninit();
        let mut json = MaybeUninit::uninit();
        // mkdir is attempted even if an earlier append failed. Only a
        // successful final close of the document permits the SD write.
        let mut rows = Visit {
            vector: &mut self.vector,
            codec: &mut self.codec,
        };
        let kind = rows.vector.kind();
        // SAFETY: append borrows only the file. Rows borrow the other fields.
        let ok = unsafe {
            let ctx = ptr::from_mut(file);
            wire::xp_store_output(
                storage.as_mut_ptr(),
                ctx.cast(),
                append::<F>,
                json.as_mut_ptr(),
            );
            xp_store_rows_save(kind, json.assume_init_ref(), &mut rows);
            (*ctx).mkdir();
            wire::xp_store_output_finish(json.assume_init_ref())
        } && self.file.write();
        self.file.close();
        self.file.lock(false);
        ok
    }
    // Mutation precedes the file lock. A failed write does not undo it.
    #[cfg(test)]
    pub fn put(&mut self, index: Option<usize>, row: Server<'_>) -> bool {
        self.put_fields(index, |i| row[i])
    }
    pub fn put_fields<'a>(
        &mut self,
        index: Option<usize>,
        field: impl Fn(usize) -> &'a [u8],
    ) -> bool {
        let i = index.unwrap_or(usize::MAX);
        if !xp_store_index_action(self.vector.count(), i, index.is_none()) {
            return false;
        }
        if index.is_none() {
            self.vector.reset()
        }
        for f in 0..8 {
            self.vector.set(i, f, field(f))
        }
        if index.is_none() {
            self.vector.append()
        }
        self.save()
    }
    /// OpdsTokenStore::get: the row whose first field equals `key`.
    pub fn find(&mut self, key: &[u8]) -> Option<usize> {
        (&Visit {
            vector: &mut self.vector,
            codec: &mut self.codec,
        } as &dyn Rows)
            .find(key)
    }
    pub fn token_put(&mut self, fields: [&[u8]; 4]) -> bool {
        !(&mut Visit {
            vector: &mut self.vector,
            codec: &mut self.codec,
        } as &mut dyn Rows)
            .change_token(fields)
            || self.save()
    }
    pub fn remove(&mut self, index: usize) -> bool {
        if !xp_store_index_action(self.vector.count(), index, false) {
            return false;
        }
        self.vector.erase(index);
        self.save()
    }
}

#[cfg(not(test))]
use core::cell::UnsafeCell;
#[cfg(not(test))]
use device::{xp_servers_resave_failed, Pending};
// app-test builds compile it for the settings_store credential oracle.
#[cfg(not(test))]
#[cfg_attr(feature = "app-test", allow(dead_code))]
#[path = "browser.rs"]
pub(crate) mod browser;
#[cfg(not(test))]
#[path = "opds_device.rs"]
pub(crate) mod device;
