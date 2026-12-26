//! Persistence policy and shared store codecs.
#[path = "settings/ble.rs"]
mod ble;
#[cfg(not(test))]
#[path = "settings/document.rs"]
mod document;
#[cfg(not(test))]
#[path = "settings/folders.rs"]
pub(crate) mod folders;
#[cfg(not(test))]
#[path = "settings/recent.rs"]
pub(crate) mod recent;
#[cfg(not(test))]
#[path = "settings/save.rs"]
pub(crate) mod save;
#[path = "settings/sync.rs"]
pub(crate) mod sync;
#[cfg(not(test))]
#[path = "settings/table.rs"]
pub(crate) mod table;
#[cfg(not(test))]
#[path = "settings/wifi.rs"]
pub(crate) mod wifi;
#[path = "settings/wire.rs"]
pub(crate) mod wire;
use core::ffi::c_void;
use core::ptr;

#[repr(u32)]
#[derive(Clone, Copy)]
enum JsonQuery {
    Null = 0,
    ArraySize = 1,
    U8 = 2,
    U16 = 3,
    U32 = 4,
    Usize = 5,
    IsUsize = 6,
    IsU32 = 7,
    IsInt = 8,
    Int = 9,
    IsU8 = 10,
    Bool = 11,
    IsString = 12,
    IsU16 = 13,
    ConvertedU8 = 14,
}
#[repr(u32)]
#[derive(Clone, Copy)]
enum JsonWrite {
    Array = 0,
    Number = 1,
    Bool = 2,
    String = 3,
    BorrowedString = 4,
}
#[repr(u32)]
#[derive(Clone, Copy)]
pub(crate) enum StoreKind {
    Recent = 0,
    Opds = 2,
    Tokens = 3,
    Passphrases = 4,
}
#[repr(u32)]
#[derive(Clone, Copy)]
enum RowEvent {
    Loaded = 7,
    Resave = 8,
}
#[repr(u32)]
#[derive(Clone, Copy)]
enum PersistLeaf {
    Exists = 0,
    Read = 1,
    Parse = 2,
    Mkdir = 3,
    Serialize = 4,
    Write = 5,
}
#[repr(C)]
pub struct FileOps {
    pub(crate) ctx: *mut c_void,
    pub(crate) read: unsafe extern "C" fn(*mut c_void, *mut u8, usize) -> i32,
    pub(crate) write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> usize,
    pub(crate) seek: unsafe extern "C" fn(*mut c_void, usize) -> bool,
}

#[repr(C)]
pub struct Writer {
    fill: usize,
    pos: usize,
    ok: bool,
}

#[repr(C)]
pub struct Reader {
    fill: usize,
    off: usize,
    start: usize,
}

impl Writer {
    pub(crate) fn new(position: usize) -> Self {
        Self {
            fill: 0,
            pos: position,
            ok: true,
        }
    }

    pub(crate) fn position(&self) -> usize {
        self.pos
    }
}

impl Reader {
    pub(crate) fn new(position: usize) -> Self {
        Self {
            fill: 0,
            off: 0,
            start: position,
        }
    }

    pub(crate) fn position(&self) -> usize {
        self.start.wrapping_add(self.off)
    }
}

unsafe fn flush(writer: &mut Writer, buffer: *const u8, ops: &FileOps) {
    if writer.fill != 0 {
        writer.ok &= (ops.write)(ops.ctx, buffer, writer.fill) == writer.fill;
        writer.fill = 0;
    }
}

/// # Safety
/// State, buffer and callbacks must be valid for the call; the file is exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn xp_store_buffer_write(
    state: *mut Writer,
    buffer: *mut u8,
    cap: usize,
    ops: *const FileOps,
    src: *const u8,
    len: usize,
) {
    let (state, ops) = (&mut *state, &*ops);
    state.pos = state.pos.wrapping_add(len);
    if state.fill.wrapping_add(len) > cap {
        flush(state, buffer, ops);
    }
    if len >= cap {
        state.ok &= (ops.write)(ops.ctx, src, len) == len;
    } else {
        if len != 0 {
            ptr::copy_nonoverlapping(src, buffer.add(state.fill), len);
        }
        state.fill += len;
    }
}

/// # Safety
/// Same contract as xp_store_buffer_write.
#[no_mangle]
pub unsafe extern "C" fn xp_store_buffer_flush(
    state: *mut Writer,
    buffer: *const u8,
    ops: *const FileOps,
) -> bool {
    let state = &mut *state;
    flush(state, buffer, &*ops);
    state.ok
}

/// # Safety
/// State, buffer and destination are valid and disjoint for their capacities.
#[no_mangle]
pub unsafe extern "C" fn xp_store_buffer_read(
    state: *mut Reader,
    buffer: *mut u8,
    cap: usize,
    ops: *const FileOps,
    dst: *mut u8,
    mut len: usize,
) -> usize {
    let (state, ops) = (&mut *state, &*ops);
    if cap == 0 {
        let got = (ops.read)(ops.ctx, dst, len).max(0) as usize;
        state.start = state.start.wrapping_add(got);
        return got;
    }
    let mut total = 0;
    while len != 0 {
        if state.off == state.fill {
            state.start = state.start.wrapping_add(state.fill);
            state.off = 0;
            state.fill = (ops.read)(ops.ctx, buffer, cap).max(0) as usize;
            if state.fill == 0 {
                break;
            }
        }
        let chunk = len.min(state.fill - state.off);
        ptr::copy_nonoverlapping(buffer.add(state.off), dst.add(total), chunk);
        state.off += chunk;
        len -= chunk;
        total += chunk;
    }
    total
}

/// # Safety
/// The state and callbacks are valid and exclusively borrowed.
#[no_mangle]
pub unsafe extern "C" fn xp_store_buffer_seek(
    state: *mut Reader,
    cap: usize,
    ops: *const FileOps,
    target: usize,
) -> bool {
    let (state, ops) = (&mut *state, &*ops);
    if cap != 0 && target >= state.start && target < state.start.wrapping_add(state.fill) {
        state.off = target - state.start;
        return true;
    }
    if !(ops.seek)(ops.ctx, target) {
        return false;
    }
    state.start = target;
    state.fill = 0;
    state.off = 0;
    true
}

pub(crate) fn transform(data: &mut [u8], key: &[u8; 6]) {
    for (i, byte) in data.iter_mut().enumerate() {
        *byte ^= key[i % key.len()];
    }
}

unsafe extern "C" {
    // SAFETY: the two native Home callbacks only read this aligned word atomically.
    // The server owner is its sole writer, even during a reload.
    safe static XP_SERVER_LEN: AtomicUsize;
    // Device NVS primitives. Only the secret owner acquires and releases this lock.
    pub(crate) safe fn xp_secret_lock();
    pub(crate) safe fn xp_secret_unlock();
    pub(crate) safe fn xp_secret_open(handle: &mut u32) -> bool;
    pub(crate) safe fn xp_secret_read(handle: u32, bytes: &mut [u8; 32], length: &mut usize) -> u8;
    pub(crate) safe fn xp_secret_random(bytes: &mut [u8; 32]);
    pub(crate) safe fn xp_secret_write(handle: u32, bytes: &[u8; 32]) -> bool;
    pub(crate) safe fn xp_secret_commit(handle: u32) -> bool;
    pub(crate) safe fn xp_secret_close(handle: u32);
    pub(crate) safe fn xp_secret_unavailable();

    safe fn xp_credential_lock(kind: u32, take: bool);
    safe fn xp_credential_loaded(kind: u32, n: usize, resave: bool);
    fn xp_credential_encoded(text: TextPtr, temporary: TextPtr, ok: bool) -> Bytes;
    fn xp_strings_grow(p: TextPtr, n: usize, old: usize, capacity: usize) -> TextPtr;
    fn xp_strings_clear(p: TextPtr, rows: usize, width: usize);
    fn xp_strings_drop(p: TextPtr, n: usize);
    fn xp_strings_init(p: TextPtr, n: usize);
    fn xp_strings_move(p: TextPtr, offset: usize, row: TextPtr, width: usize);
    fn xp_strings_erase(p: TextPtr, offset: usize, n: usize, width: usize);
    fn xp_strings_at(p: TextPtr, i: usize) -> TextPtr;
    fn xp_strings_read(p: TextPtr, i: usize) -> Bytes;
    fn xp_strings_assign(p: TextPtr, i: usize, b: Bytes);
    fn xp_store_init(p: *mut c_void);
    fn xp_store_destroy(p: *mut c_void);
    fn xp_store_acquire(store: *mut NativeStore);
    fn xp_store_release(store: *mut NativeStore, ok: bool) -> bool;
    fn xp_store_resize_text(output: *mut c_void, size: usize) -> *mut u8;
    fn xp_store_reserve(p: *mut c_void, n: usize) -> bool;
    fn xp_store_append(p: *mut c_void, data: *const u8, n: usize) -> bool;
    safe fn xp_store_mkdir();
    fn xp_store_exists(path: *const core::ffi::c_char) -> bool;
    fn xp_store_read(path: *const core::ffi::c_char, data: *mut c_void) -> Bytes;
    fn xp_store_write(path: *const core::ffi::c_char, data: *mut c_void) -> bool;
    fn xp_store_log(event: u32, path: *const core::ffi::c_char, n: i32);
    fn xp_store_key() -> *const u8;
    fn xp_store_encode_base64(
        dst: *mut u8,
        capacity: usize,
        written: *mut usize,
        src: *const u8,
        len: usize,
    ) -> i32;
    fn xp_store_decode_base64(
        dst: *mut u8,
        capacity: usize,
        written: *mut usize,
        src: *const u8,
        len: usize,
    ) -> i32;
}

/// # Safety
/// The caller lends a fresh Arduino String and a readable plaintext span.
/// Reserve once, then append at the original 48-byte boundaries. Each block
/// spans whole hardware keys and Base64 quanta except for the last one.
#[no_mangle]
pub unsafe extern "C" fn xp_store_encode(output: *mut c_void, plain: Bytes) -> bool {
    if plain.len == 0 {
        return true;
    }
    let groups = plain.len.div_ceil(3);
    if groups > (u32::MAX / 4) as usize || !xp_store_reserve(output, groups * 4) {
        return false;
    }
    let mut block = [0; 48];
    let mut encoded = [0; 65];
    for part in core::slice::from_raw_parts(plain.data, plain.len).chunks(block.len()) {
        block[..part.len()].copy_from_slice(part);
        transform(&mut block[..part.len()], &*xp_store_key().cast());
        let mut n = 0;
        if xp_store_encode_base64(
            encoded.as_mut_ptr(),
            encoded.len(),
            &mut n,
            block.as_ptr(),
            part.len(),
        ) != 0
            || !xp_store_append(output, encoded.as_ptr(), n)
        {
            return false;
        }
    }
    true
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub(crate) data: *const u8,
    pub(crate) len: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct JsonPath {
    key: *const core::ffi::c_char,
    index: usize,
    field: *const core::ffi::c_char,
    subindex: usize,
    subfield: *const core::ffi::c_char,
    static_keys: bool,
}
impl JsonPath {
    fn root(key: &'static core::ffi::CStr) -> Self {
        Self {
            key: key.as_ptr(),
            index: usize::MAX,
            field: ptr::null(),
            subindex: usize::MAX,
            subfield: ptr::null(),
            static_keys: true,
        }
    }
    fn field(mut self, index: usize, field: &'static core::ffi::CStr) -> Self {
        self.index = index;
        self.field = field.as_ptr();
        self
    }
}

#[repr(C)]
pub struct JsonOps {
    ctx: *mut c_void,
    number: unsafe extern "C" fn(*mut c_void, *const JsonPath, u32, u64) -> u64,
    text: unsafe extern "C" fn(*mut c_void, *const JsonPath) -> Bytes,
    put: unsafe extern "C" fn(*mut c_void, *const JsonPath, u32, u64, Bytes),
}
impl JsonOps {
    #[inline(never)]
    unsafe fn root_num(
        &self,
        key: &'static core::ffi::CStr,
        kind: JsonQuery,
        fallback: u64,
    ) -> u64 {
        self.num(&JsonPath::root(key), kind, fallback)
    }
    #[inline(never)]
    unsafe fn root_put(&self, key: &'static core::ffi::CStr, kind: JsonWrite, value: u64) {
        self.put(&JsonPath::root(key), kind, value);
    }
    #[inline(never)]
    unsafe fn root_text(&self, key: &'static core::ffi::CStr) -> Bytes {
        self.text(&JsonPath::root(key))
    }
    unsafe fn num(&self, p: &JsonPath, kind: JsonQuery, fallback: u64) -> u64 {
        (self.number)(self.ctx, p, kind as u32, fallback)
    }
    unsafe fn text(&self, p: &JsonPath) -> Bytes {
        (self.text)(self.ctx, p)
    }
    unsafe fn put(&self, p: &JsonPath, kind: JsonWrite, number: u64) {
        (self.put)(
            self.ctx,
            p,
            kind as u32,
            number,
            Bytes {
                data: ptr::null(),
                len: 0,
            },
        );
    }
}

// Data is a contiguous block of live std::strings. Only the allocation
// primitives stay native so their fatal-new sites, layout and SSO survive.
// The bounds are eight rows of at most eight fields. All writes are on
// setup or the active catalog/transfer task under its existing visit rules.
// Home reads only the count. It must never wait for an SD operation.
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicUsize, Ordering::Relaxed};
type TextPtr = *mut c_void;

struct Block {
    data: AtomicPtr<c_void>,
    capacity: AtomicUsize,
}
impl Block {
    const fn new() -> Self {
        Self {
            data: AtomicPtr::new(ptr::null_mut()),
            capacity: AtomicUsize::new(0),
        }
    }
}

static SERVERS: Block = Block::new();
static TOKENS: Block = Block::new();
static HASHES: Block = Block::new();
static BLOCKED: AtomicBool = AtomicBool::new(false);

impl StoreKind {
    fn block(self) -> &'static Block {
        match self {
            Self::Opds => &SERVERS,
            Self::Tokens => &TOKENS,
            Self::Passphrases => &HASHES,
            Self::Recent => unreachable!(),
        }
    }
    fn width(self) -> usize {
        match self {
            Self::Opds => 8,
            Self::Tokens => 4,
            Self::Passphrases => 2,
            Self::Recent => unreachable!(),
        }
    }
    fn path(self) -> &'static core::ffi::CStr {
        match self {
            Self::Opds => opds::PATH,
            Self::Tokens => c"/.crosspoint/opds_tokens.json",
            Self::Passphrases => c"/.crosspoint/lcp_passphrases.json",
            Self::Recent => unreachable!(),
        }
    }
    fn len(self) -> &'static AtomicUsize {
        static TOKEN_LEN: AtomicUsize = AtomicUsize::new(0);
        static HASH_LEN: AtomicUsize = AtomicUsize::new(0);
        match self {
            Self::Opds => &XP_SERVER_LEN,
            Self::Tokens => &TOKEN_LEN,
            Self::Passphrases => &HASH_LEN,
            Self::Recent => unreachable!(),
        }
    }
    fn count(self) -> usize {
        self.len().load(Relaxed)
    }
    fn data(self) -> TextPtr {
        self.block().data.load(Relaxed)
    }
}

// The schema borrows one operation. Boot decodes into native string storage,
// while a browser visit uses the existing fallible byte scratch.
trait Rows {
    fn count(&self) -> usize;
    fn get(&self, row: usize, field: u32) -> &[u8];
    fn set(&mut self, row: usize, field: u32, bytes: &[u8]);
    fn clear(&mut self);
    fn reserve(&mut self, n: usize);
    fn reset(&mut self);
    fn append(&mut self);
    fn erase(&mut self, index: usize);
    fn loaded(&mut self, resave: bool);
    fn decode(&mut self, field: u32, bytes: &[u8], limit: usize) -> bool;
    fn encoded(&mut self, row: usize, field: u32) -> Bytes;
}

impl dyn Rows + '_ {
    fn find(&self, key: &[u8]) -> Option<usize> {
        (0..self.count()).find(|&i| self.get(i, 0) == key)
    }
    // Return true only when a write is due. Mutations precede the file lock.
    fn change_token(&mut self, fields: [&[u8]; 4]) -> bool {
        let found = self.find(fields[0]);
        if fields[1].is_empty() {
            if let Some(i) = found {
                self.erase(i);
            }
            return found.is_some();
        }
        if let Some(i) = found {
            if (1..4).all(|f| self.get(i, f as u32) == fields[f]) {
                return false;
            }
            for (f, &text) in fields.iter().enumerate().skip(1) {
                self.set(i, f as u32, text);
            }
        } else {
            if self.count() >= 8 {
                self.erase(0);
            }
            for (f, text) in fields.iter().enumerate() {
                self.set(usize::MAX, f as u32, text);
            }
            self.append();
        }
        true
    }
    unsafe fn emit(&mut self, json: &JsonOps, path: &JsonPath, i: usize, f: u32, hidden: bool) {
        let value = if hidden {
            self.encoded(i, f)
        } else {
            opds::span(self.get(i, f))
        };
        (json.put)(json.ctx, path, JsonWrite::String as u32, 0, value);
    }
}

// Boot and browser saves use the same collection names and field order.
fn collection(kind: StoreKind) -> JsonPath {
    JsonPath::root(match kind {
        StoreKind::Recent => c"books",
        StoreKind::Opds => c"servers",
        StoreKind::Tokens => c"tokens",
        StoreKind::Passphrases => c"passphrases",
    })
}
fn fields(kind: StoreKind) -> &'static [&'static core::ffi::CStr] {
    match kind {
        StoreKind::Recent => &[c"path", c"title", c"author", c"coverBmpPath"],
        StoreKind::Opds => &[c"name", c"url", c"username", c"password_obf"],
        StoreKind::Passphrases => &[c"provider", c"key_obf"],
        StoreKind::Tokens => &[c"url", c"access_obf", c"refresh_obf", c"refresh_url"],
    }
}

// Stable Rust symbol names for the linked OPDS stack bounds in opds_rebind.py.
// SAFETY: callers keep the document and the row scratch live until return.
#[no_mangle]
#[inline(never)]
unsafe fn xp_store_rows_load(kind: StoreKind, json: &JsonOps, rows: &mut dyn Rows) -> bool {
    let root = collection(kind);
    let text = |p: &JsonPath| opds::slice(json.text(p));
    rows.clear();
    let size = json.num(&root, JsonQuery::ArraySize, 0) as usize;
    rows.reserve(size.min(8));
    let mut resave = false;
    for index in 0..size {
        if rows.count() >= 8 {
            break;
        }
        rows.reset();
        let keys = fields(kind);
        let field = |f: usize| text(&root.field(index, keys[f]));
        rows.set(usize::MAX, 0, field(0));
        match kind {
            StoreKind::Recent => unreachable!(),
            StoreKind::Opds => {
                rows.set(usize::MAX, 1, field(1));
                rows.set(usize::MAX, 2, field(2));
                if !rows.decode(3, field(3), usize::MAX) {
                    let plain = text(&root.field(index, c"password"));
                    rows.set(usize::MAX, 3, plain);
                    resave |= !plain.is_empty();
                }
                let mut path = root.field(index, c"headers");
                let headers = (json.num(&path, JsonQuery::ArraySize, 0) as usize).min(2);
                for h in 0..headers {
                    path.subindex = h;
                    path.subfield = c"name".as_ptr();
                    rows.set(usize::MAX, 4 + h as u32 * 2, text(&path));
                    path.subfield = c"value_obf".as_ptr();
                    rows.decode(5 + h as u32 * 2, text(&path), usize::MAX);
                }
            }
            StoreKind::Passphrases => {
                // The legacy store accepts any nonempty decode up to 64 bytes.
                if rows.get(usize::MAX, 0).is_empty() {
                    continue;
                }
                rows.decode(1, field(1), 64);
                if rows.get(usize::MAX, 1).is_empty() {
                    continue;
                }
            }
            StoreKind::Tokens => {
                if rows.get(usize::MAX, 0).is_empty() {
                    continue;
                }
                rows.decode(1, field(1), 2048);
                rows.decode(2, field(2), 2048);
                rows.set(usize::MAX, 3, field(3));
            }
        }
        rows.append();
    }
    rows.reset();
    rows.loaded(resave);
    resave
}

#[no_mangle]
#[inline(never)]
unsafe fn xp_store_rows_save(kind: StoreKind, json: &JsonOps, rows: &mut dyn Rows) {
    let root = collection(kind);
    json.put(&root, JsonWrite::Array, 0);
    for index in 0..rows.count() {
        for (field, key) in fields(kind).iter().enumerate() {
            let obf = match kind {
                StoreKind::Opds => field == 3,
                StoreKind::Passphrases => field == 1,
                StoreKind::Tokens => field == 1 || field == 2,
                StoreKind::Recent => false,
            };
            rows.emit(json, &root.field(index, key), index, field as u32, obf);
        }
        if matches!(kind, StoreKind::Opds) {
            let mut path = root.field(index, c"headers");
            json.put(&path, JsonWrite::Array, 0);
            for h in 0..2 {
                path.subindex = h;
                path.subfield = c"name".as_ptr();
                rows.emit(json, &path, index, 4 + h as u32 * 2, false);
                path.subfield = c"value_obf".as_ptr();
                rows.emit(json, &path, index, 5 + h as u32 * 2, true);
            }
        }
    }
}

#[repr(C)]
struct Cycle {
    count: u32,
    state: u32,
}

#[repr(C)]
pub struct State {
    ctx: *mut c_void,
    path_get: unsafe extern "C" fn(*mut c_void) -> Bytes,
    path_set: unsafe extern "C" fn(*mut c_void, Bytes),
    sleep: *mut Cycle,
    overlay: *mut Cycle,
    load_count: *mut u8,
    from_reader: *mut bool,
    boot: *mut bool,
}

impl State {
    fn cycles(&self) -> [(&'static core::ffi::CStr, *mut u32); 4] {
        [
            (
                c"sleepLcgCount",
                self.sleep
                    .cast::<u8>()
                    .wrapping_add(core::mem::offset_of!(Cycle, count))
                    .cast(),
            ),
            (
                c"sleepLcgState",
                self.sleep
                    .cast::<u8>()
                    .wrapping_add(core::mem::offset_of!(Cycle, state))
                    .cast(),
            ),
            (
                c"sleepOverlayLcgCount",
                self.overlay
                    .cast::<u8>()
                    .wrapping_add(core::mem::offset_of!(Cycle, count))
                    .cast(),
            ),
            (
                c"sleepOverlayLcgState",
                self.overlay
                    .cast::<u8>()
                    .wrapping_add(core::mem::offset_of!(Cycle, state))
                    .cast(),
            ),
        ]
    }
}

/// # Safety
/// State fields are valid, nonoverlapping and exclusively borrowed for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_store_state_load(state: *const State, json: *const JsonOps) {
    let (state, json) = (&*state, &*json);
    (state.path_set)(state.ctx, json.root_text(c"openEpubPath"));
    for (key, field) in state.cycles() {
        *field = json.root_num(key, JsonQuery::U32, 0) as u32;
    }
    *state.load_count = json.root_num(c"readerActivityLoadCount", JsonQuery::U8, 0) as u8;
    *state.from_reader = json.root_num(c"lastSleepFromReader", JsonQuery::Bool, 0) != 0;
    *state.boot = json.root_num(c"showBootScreen", JsonQuery::Bool, 1) != 0;
}

/// # Safety
/// State and its fields remain valid for the call; save does not mutate the state.
#[no_mangle]
pub unsafe extern "C" fn xp_store_state_save(state: *const State, json: *const JsonOps) {
    let (state, json) = (&*state, &*json);
    (json.put)(
        json.ctx,
        &JsonPath::root(c"openEpubPath"),
        3,
        0,
        (state.path_get)(state.ctx),
    );
    for (key, field) in state.cycles() {
        json.root_put(key, JsonWrite::Number, u64::from(*field));
    }
    json.root_put(
        c"readerActivityLoadCount",
        JsonWrite::Number,
        *state.load_count as u64,
    );
    json.root_put(
        c"lastSleepFromReader",
        JsonWrite::Bool,
        *state.from_reader as u64,
    );
    json.root_put(c"showBootScreen", JsonWrite::Bool, *state.boot as u64);
}

/// # Safety
/// Path is terminated and data is a native String. The input and its model
/// borrow this String until the caller closes the parsed document.
unsafe fn read_document(
    path: *const core::ffi::c_char,
    data: *mut c_void,
    storage: *mut wire::Storage,
    ops: *mut JsonOps,
) -> bool {
    if !xp_store_exists(path) {
        return false;
    }
    let bytes = xp_store_read(path, data);
    if bytes.len == 0 {
        xp_store_log(3, path, 0);
        return false;
    }
    let error = wire::xp_store_input(storage, path, bytes, ops);
    if error != 0 {
        xp_store_log(4, path, error as i32);
    }
    error == 0
}

// SAFETY: the caller provides a stationary, initialized document String.
// Close the parser before returning to its owner, even on migration.
#[cfg(not(test))]
unsafe fn read_credentials(kind: StoreKind, p: TextPtr) -> Option<bool> {
    let mut input = core::mem::MaybeUninit::uninit();
    let mut json = core::mem::MaybeUninit::uninit();
    if !read_document(
        kind.path().as_ptr(),
        p,
        input.as_mut_ptr(),
        json.as_mut_ptr(),
    ) {
        return None;
    }
    let resave = kind.parse(json.assume_init_ref());
    wire::xp_store_input_close(input.as_mut_ptr());
    Some(resave)
}

// SAFETY: the output String and parser context stay live through the write.
#[cfg(not(test))]
unsafe fn write_credentials(kind: StoreKind, p: TextPtr) -> bool {
    let path = kind.path().as_ptr();
    let mut storage = core::mem::MaybeUninit::uninit();
    let mut json = core::mem::MaybeUninit::uninit();
    wire::xp_store_output(storage.as_mut_ptr(), p, xp_store_append, json.as_mut_ptr());
    let out = json.assume_init_ref();
    kind.emit(out);
    let ok = xp_store_write_document(path, p, out);
    if !ok {
        xp_store_log(0, path, 0)
    }
    ok
}

/// # Safety
/// The output owns the final append to the same native String. The calling
/// store keeps its mutex through mkdir, finalization and synchronous write.
#[no_mangle]
pub unsafe extern "C" fn xp_store_write_document(
    path: *const core::ffi::c_char,
    data: *mut c_void,
    ops: &JsonOps,
) -> bool {
    xp_store_mkdir();
    wire::xp_store_output_finish(ops) && xp_store_write(path, data)
}

#[repr(C)]
pub struct PersistOps {
    ctx: *mut c_void,
    // The reader uses mkdir and write. The historical bookmark oracle uses all six.
    call: unsafe extern "C" fn(*mut c_void, u32) -> bool,
}
impl PersistOps {
    pub(crate) unsafe fn save(&self, finish: impl FnOnce() -> bool) -> bool {
        (self.call)(self.ctx, PersistLeaf::Mkdir as u32);
        finish() && (self.call)(self.ctx, PersistLeaf::Write as u32)
    }
}
/// # Safety
/// The context and callbacks remain valid until return.
/// Status: 0 success, 1 missing, 2 empty read, 3 parse error, 4 write failure.
#[no_mangle]
pub unsafe extern "C" fn xp_store_document(ops: *const PersistOps, save: bool) -> u32 {
    let ops = &*ops;
    if save {
        if ops.save(|| (ops.call)(ops.ctx, PersistLeaf::Serialize as u32)) {
            0
        } else {
            4
        }
    } else if !(ops.call)(ops.ctx, PersistLeaf::Exists as u32) {
        1
    } else if !(ops.call)(ops.ctx, PersistLeaf::Read as u32) {
        2
    } else if !(ops.call)(ops.ctx, PersistLeaf::Parse as u32) {
        3
    } else {
        0
    }
}

/// Opaque native record containing the existing mutex and migration flags.
#[repr(C)]
pub struct NativeStore {
    _private: [u8; 0],
}

#[repr(C)]
pub struct Load {
    input: core::mem::MaybeUninit<wire::Storage>,
    text: core::mem::MaybeUninit<[usize; 8]>,
}

/// # Safety
/// The native owner lends a fresh, stationary slot and a terminated path.
/// On success it must finish once, on the same task, after reading the model.
#[no_mangle]
pub unsafe extern "C" fn xp_store_begin_load(
    store: *mut NativeStore,
    path: *const core::ffi::c_char,
    slot: &mut Load,
    model: *mut JsonOps,
) -> bool {
    xp_store_acquire(store);
    let text = slot.text.as_mut_ptr().cast();
    xp_store_init(text);
    if read_document(path, text, slot.input.as_mut_ptr(), model) {
        return true;
    }
    xp_store_destroy(text);
    xp_store_release(store, false);
    false
}

/// # Safety
/// The model from a successful begin has expired. The store and slot are
/// the original pair. A migration can save only after releasing the lock.
#[no_mangle]
pub unsafe extern "C" fn xp_store_finish_load(
    store: *mut NativeStore,
    slot: &mut Load,
    ok: bool,
    resave: &mut bool,
) -> bool {
    wire::xp_store_input_close(slot.input.as_mut_ptr());
    xp_store_destroy(slot.text.as_mut_ptr().cast());
    let requested = xp_store_release(store, ok);
    *resave = ok && requested;
    ok
}

#[path = "settings/codec.rs"]
mod codec;

#[repr(u32)]
pub enum Decoded {
    Invalid,
    TooLong,
    Value,
    Migrate,
}

/// # Safety
/// The owner lends a fresh, exclusive native string. For the login it
/// lends a locked document with NUL-terminated text, otherwise a nullable
/// encoded C string. Each JSON lookup expires the preceding text.
#[no_mangle]
pub unsafe extern "C" fn xp_store_decode(
    output: *mut c_void,
    login: Option<&JsonOps>,
    encoded: *const core::ffi::c_char,
    limit: usize,
) -> Decoded {
    let encoded = match login {
        Some(doc) => doc.root_text(c"password_obf").data.cast(),
        None => encoded,
    };
    let bytes = if encoded.is_null() {
        &[]
    } else {
        core::ffi::CStr::from_ptr(encoded).to_bytes()
    };
    let result = codec::decode(bytes, limit, codec::Destination::Native(output));
    let Some(doc) = login else {
        return match result {
            Ok(()) => Decoded::Value,
            Err(codec::Error::TooLong) => Decoded::TooLong,
            Err(_) => Decoded::Invalid,
        };
    };
    // Failed Base64 can leave capacity in the temporary. Drop it before
    // looking up legacy text. This lookup also occurs on success.
    if result.is_err() {
        xp_strings_drop(output, 1);
        xp_strings_init(output, 1);
    }
    let legacy = cbytes(doc.root_text(c"password").data);
    match result {
        Ok(()) => Decoded::Value,
        Err(codec::Error::Invalid) if legacy.len <= limit => {
            xp_strings_assign(output, 0, legacy);
            if legacy.len == 0 {
                Decoded::Value
            } else {
                Decoded::Migrate
            }
        }
        Err(codec::Error::Memory) => Decoded::Invalid,
        Err(_) => Decoded::TooLong,
    }
}

pub(crate) unsafe fn cbytes(data: *const u8) -> Bytes {
    let mut len = 0;
    while *data.add(len) != 0 {
        len += 1;
    }
    Bytes { data, len }
}
pub(crate) unsafe fn copy_field(dst: *mut u8, capacity: usize, src: Bytes) {
    if capacity == 0 {
        return;
    }
    let mut len = 0;
    while len < src.len.min(capacity - 1) && *src.data.add(len) != 0 {
        len += 1;
    }
    if dst != src.data.cast_mut() && len != 0 {
        ptr::copy(src.data, dst, len);
    }
    ptr::write_bytes(dst.add(len), 0, capacity - len);
}
#[no_mangle]
pub extern "C" fn xp_setting_line_compression(_sd: bool, spacing: u8) -> f32 {
    [1.0, 1.1, 1.2, 1.3, 1.45, 1.6, 1.75]
        .get(usize::from(spacing))
        .copied()
        .unwrap_or(1.2)
}
pub(crate) fn xp_setting_sleep_ms(minutes: u8) -> u32 {
    if minutes >= 31 {
        0
    } else {
        minutes.clamp(1, 30) as u32 * 60000
    }
}
#[no_mangle]
pub extern "C" fn xp_setting_refresh(value: u8) -> i32 {
    match value {
        0 => 1,
        1 => 5,
        2 => 10,
        4 => 30,
        5 => i32::MAX,
        _ => 15,
    }
}

pub(crate) fn xp_store_index_action(count: usize, index: usize, add: bool) -> bool {
    if add {
        count < 8
    } else {
        index < count
    }
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn xp_servers_load() -> bool {
    StoreKind::Opds.load()
}
#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn xp_tokens_load() -> bool {
    StoreKind::Tokens.load()
}
#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn xp_passphrases_load() -> bool {
    StoreKind::Passphrases.load()
}

#[no_mangle]
pub extern "C" fn xp_store_string_length(
    len: u32,
    max_length: usize,
    string_max: usize,
    remaining: i32,
) -> bool {
    len as usize <= max_length
        && len as usize <= string_max
        && len <= i32::MAX as u32
        && remaining >= 0
        && len <= remaining as u32
}

#[path = "settings/opds.rs"]
pub(crate) mod opds;
