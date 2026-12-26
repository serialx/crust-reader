//! OPDS borrows the native vector. No leaf here invokes PersistableStore,
//! StoreBridge's obfuscation callbacks, or another Rust export via C++.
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
    const KIND: StoreKind = StoreKind::Opds;
    const PATH: &'static core::ffi::CStr = PATH;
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

fn span(bytes: &[u8]) -> Bytes {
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

// Supply Rust callbacks to the existing OPDS schema. No native callback
// table escapes this synchronous call. Only OPDS operations are valid.
struct Bridge<'a, V, C> {
    vector: &'a mut V,
    codec: &'a mut C,
}

impl<V: Vector, C: Codec> Bridge<'_, V, C> {
    unsafe extern "C" fn count(p: *mut c_void) -> usize {
        (*p.cast::<Self>()).vector.count()
    }
    unsafe extern "C" fn edit(p: *mut c_void, op: u32, n: usize) {
        let v = &mut *(*p.cast::<Self>()).vector;
        match op {
            x if x == RowEdit::Clear as u32 => v.clear(),
            x if x == RowEdit::Reserve as u32 => v.reserve(n),
            x if x == RowEdit::ResetScratch as u32 => v.reset(),
            x if x == RowEdit::AppendScratch as u32 => v.append(),
            // Only the token vector erases or appends by move.
            x if x == RowEdit::Erase as u32 => v.erase(n),
            x if x == RowEdit::AppendMove as u32 => v.append(),
            _ => unreachable!(),
        }
    }
    unsafe extern "C" fn get(p: *mut c_void, i: usize, f: u32) -> Bytes {
        span((*p.cast::<Self>()).vector.field(i, f as usize))
    }
    unsafe extern "C" fn set(p: *mut c_void, i: usize, f: u32, b: Bytes, _: usize) -> *mut u8 {
        (*p.cast::<Self>()).vector.set(i, f as usize, slice(b));
        ptr::null_mut()
    }
    unsafe extern "C" fn decode(p: *mut c_void, f: u32, b: Bytes, _: usize) -> u32 {
        let this = &mut *p.cast::<Self>();
        let input = slice(b).split(|&x| x == 0).next().unwrap_or_default();
        let decoded = if input.is_empty() {
            None
        } else {
            let key = this.codec.key();
            this.codec.base64_decode(input).map(|data| {
                transform(data, &key);
                &*data
            })
        };
        this.vector
            .set(usize::MAX, f as usize, decoded.unwrap_or_default());
        u32::from(decoded.is_some())
    }
    unsafe extern "C" fn encoded(p: *mut c_void, i: usize, f: u32) -> Bytes {
        let this = &mut *p.cast::<Self>();
        let value = this.vector.field(i, f as usize);
        if value.is_empty() {
            return span(&[]);
        }
        this.codec
            .encode(value)
            .filter(|s| !s.is_empty())
            .map(span)
            .unwrap_or(Bytes {
                data: ptr::null(),
                len: usize::MAX,
            })
    }
    unsafe extern "C" fn diagnostic(p: *mut c_void, e: u32, n: usize, _: usize, _: usize) {
        (*p.cast::<Self>()).vector.diagnostic(e, n)
    }
    fn ops(&mut self) -> Rows {
        Rows {
            ctx: ptr::from_mut(self).cast(),
            count: Self::count,
            edit: Self::edit,
            get: Self::get,
            set: Self::set,
            decode: Self::decode,
            encoded: Self::encoded,
            diagnostic: Some(Self::diagnostic),
        }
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
        let mut bridge = Bridge {
            vector: &mut self.vector,
            codec: &mut self.codec,
        };
        let resave = unsafe {
            if wire::xp_store_input(
                storage.as_mut_ptr(),
                V::PATH.as_ptr(),
                span(raw),
                json.as_mut_ptr(),
            ) != 0
            {
                return None;
            }
            let resave = xp_store_rows_load(V::KIND as u32, json.as_ptr(), &bridge.ops());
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
        let mut bridge = Bridge {
            vector: &mut self.vector,
            codec: &mut self.codec,
        };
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
        let ok = unsafe {
            let ctx = ptr::from_mut(file);
            wire::xp_store_output(
                storage.as_mut_ptr(),
                ctx.cast(),
                append::<F>,
                json.as_mut_ptr(),
            );
            xp_store_rows_save(V::KIND as u32, json.as_ptr(), &bridge.ops());
            (*ctx).mkdir();
            wire::xp_store_output_finish(json.assume_init_ref())
        } && file.write();
        file.close();
        file.lock(false);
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
        let mut bridge = Bridge {
            vector: &mut self.vector,
            codec: &mut self.codec,
        };
        let index = unsafe { xp_store_find(&bridge.ops(), 0, span(key)) };
        (index != usize::MAX).then_some(index)
    }
    /// OpdsTokenStore::put: mutate without the file lock, then save unless
    /// the row was unchanged.
    pub fn token_put(&mut self, fields: [&[u8]; 4]) -> bool {
        let mut bridge = Bridge {
            vector: &mut self.vector,
            codec: &mut self.codec,
        };
        let args = fields.map(span);
        let result =
            unsafe { xp_store_mutate(&bridge.ops(), Mutation::TokenPut as u32, args.as_ptr()) };
        result == MutationResult::Unchanged as u32 || self.save()
    }
    pub fn remove(&mut self, index: usize) -> bool {
        if !xp_store_index_action(self.vector.count(), index, false) {
            return false;
        }
        self.vector.erase(index);
        self.save()
    }
}

// app-test builds compile it for the settings_store credential oracle.
#[cfg(not(test))]
#[cfg_attr(feature = "app-test", allow(dead_code))]
#[path = "browser.rs"]
pub(crate) mod browser;
#[cfg(not(test))]
#[path = "opds_device.rs"]
pub(crate) mod device;
