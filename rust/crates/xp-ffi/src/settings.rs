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
enum RowEdit {
    Clear = 0,
    Reserve = 1,
    ResetScratch = 2,
    AppendScratch = 3,
    Erase = 4,
    MoveToFront = 5,
    InsertFront = 7,
    Resize = 8,
    AppendMove = 10,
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
    InvalidLength = 1,
    OversizeLength = 2,
    OversizePassword = 3,
    LengthMismatch = 4,
    ChecksumMismatch = 5,
    InvalidChecksum = 6,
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
#[repr(u32)]
#[derive(Clone, Copy)]
enum Mutation {
    RecentAdd = 0,
    RecentUpdate = 1,
    Remove = 2,
    TokenPut = 4,
}
#[repr(u32)]
#[derive(Clone, Copy)]
enum MutationResult {
    Rejected = 0,
    Unchanged = 1,
    Updated = 2,
    Inserted = 3,
    Removed = 4,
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

#[repr(C)]
pub struct Rows {
    ctx: *mut c_void,
    count: unsafe extern "C" fn(*mut c_void) -> usize,
    // 0 clear, 1 reserve, 2 reset scratch, 3 append scratch, 4 erase, 5 rotate to front.
    edit: unsafe extern "C" fn(*mut c_void, u32, usize),
    get: unsafe extern "C" fn(*mut c_void, usize, u32) -> Bytes,
    set: unsafe extern "C" fn(*mut c_void, usize, u32, Bytes, usize) -> *mut u8,
    decode: unsafe extern "C" fn(*mut c_void, u32, Bytes, usize) -> u32,
    encoded: unsafe extern "C" fn(*mut c_void, usize, u32) -> Bytes,
    diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, usize, usize, usize)>,
}
impl Rows {
    unsafe fn count(&self) -> usize {
        (self.count)(self.ctx)
    }
    unsafe fn edit(&self, op: RowEdit, index: usize) {
        (self.edit)(self.ctx, op as u32, index)
    }
    pub(crate) unsafe fn get(&self, row: usize, field: u32) -> Bytes {
        (self.get)(self.ctx, row, field)
    }
    pub(crate) unsafe fn set(&self, row: usize, field: u32, bytes: Bytes) {
        (self.set)(self.ctx, row, field, bytes, bytes.len);
    }
    unsafe fn set_recent(&self, row: usize, field: u32, bytes: Bytes) {
        if !matches!(field, 1 | 2) || bytes.len == 0 {
            self.set(row, field, bytes);
            return;
        }
        let raw = core::slice::from_raw_parts(bytes.data, bytes.len);
        if core::str::from_utf8(raw).is_ok() {
            self.set(row, field, bytes);
            return;
        }
        let capacity = xp_core::utf8::display_text_size(raw);
        let dest = (self.set)(self.ctx, row, field, bytes, capacity);
        xp_core::utf8::repair_display_text(
            core::slice::from_raw_parts_mut(dest, capacity),
            bytes.len,
        );
    }
    unsafe fn diagnostic(&self, event: RowEvent, a: usize, b: usize, c: usize) {
        if let Some(f) = self.diagnostic {
            f(self.ctx, event as u32, a, b, c);
        }
    }
    unsafe fn decode(&self, json: &JsonOps, path: &JsonPath, field: u32, max: usize) -> u32 {
        (self.decode)(self.ctx, field, json.text(path), max)
    }
    unsafe fn emit(
        &self,
        json: &JsonOps,
        path: &JsonPath,
        row: usize,
        field: u32,
        obfuscated: bool,
    ) {
        let value = if obfuscated {
            (self.encoded)(self.ctx, row, field)
        } else {
            self.get(row, field)
        };
        (json.put)(json.ctx, path, JsonWrite::String as u32, 0, value);
    }
}

unsafe fn password(
    rows: &Rows,
    json: &JsonOps,
    root: JsonPath,
    index: usize,
    field: u32,
    max: usize,
    resave: &mut bool,
) -> bool {
    let status = rows.decode(json, &root.field(index, c"password_obf"), field, max);
    if status & 2 != 0 {
        return false;
    }
    if status & 1 == 0 {
        let text = json.text(&root.field(index, c"password"));
        if text.len > max {
            return false;
        }
        rows.set(usize::MAX, field, text);
        *resave |= text.len != 0;
    }
    true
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

/// # Safety
/// Services and their borrowed state must remain valid throughout the call.
/// Return value requests the existing post-unlock resave.
#[no_mangle]
pub unsafe extern "C" fn xp_store_rows_load(
    kind: u32,
    json: *const JsonOps,
    rows: *const Rows,
) -> bool {
    let kind = StoreKind::from_abi(kind);
    let (json, rows) = (&*json, &*rows);
    let root = collection(kind);
    let limit = if matches!(kind, StoreKind::Recent) {
        10
    } else {
        8
    };
    let load = |path: &JsonPath, field| rows.set(usize::MAX, field, json.text(path));
    rows.edit(RowEdit::Clear, 0);
    let size = json.num(&root, JsonQuery::ArraySize, 0) as usize;
    rows.edit(RowEdit::Reserve, size.min(limit));
    let mut resave = false;
    for index in 0..size {
        if rows.count() >= limit {
            break;
        }
        rows.edit(RowEdit::ResetScratch, 0);
        let keys = fields(kind);
        load(&root.field(index, keys[0]), 0);
        match kind {
            StoreKind::Recent => {
                for (field, key) in keys.iter().enumerate().skip(1) {
                    rows.set_recent(usize::MAX, field as u32, json.text(&root.field(index, key)));
                }
            }
            StoreKind::Opds => {
                load(&root.field(index, keys[1]), 1);
                load(&root.field(index, keys[2]), 2);
                password(rows, json, root, index, 3, usize::MAX, &mut resave);
                let mut path = root.field(index, c"headers");
                let headers = (json.num(&path, JsonQuery::ArraySize, 0) as usize).min(2);
                for h in 0..headers {
                    path.subindex = h;
                    path.subfield = c"name".as_ptr();
                    load(&path, 4 + h as u32 * 2);
                    path.subfield = c"value_obf".as_ptr();
                    rows.decode(json, &path, 5 + h as u32 * 2, usize::MAX);
                }
            }
            StoreKind::Passphrases => {
                // The legacy store accepts any nonempty decode up to 64 bytes.
                if rows.get(usize::MAX, 0).len == 0 {
                    continue;
                }
                rows.decode(json, &root.field(index, keys[1]), 1, 64);
                if rows.get(usize::MAX, 1).len == 0 {
                    continue;
                }
            }
            StoreKind::Tokens => {
                if rows.get(usize::MAX, 0).len == 0 {
                    continue;
                }
                rows.decode(json, &root.field(index, keys[1]), 1, 2048);
                rows.decode(json, &root.field(index, keys[2]), 2, 2048);
                load(&root.field(index, keys[3]), 3);
            }
        }
        rows.edit(RowEdit::AppendScratch, 0);
    }
    rows.edit(RowEdit::ResetScratch, 0);
    rows.diagnostic(RowEvent::Loaded, rows.count(), 0, 0);
    if resave {
        rows.diagnostic(RowEvent::Resave, 0, 0, 0);
    }
    resave
}

/// # Safety
/// Services and their borrowed state must remain valid throughout the call.
#[no_mangle]
pub unsafe extern "C" fn xp_store_rows_save(kind: u32, json: *const JsonOps, rows: *const Rows) {
    let kind = StoreKind::from_abi(kind);
    let (json, rows) = (&*json, &*rows);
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

/// Password fallback policy; size/codec work remains in the codec leaf.
#[no_mangle]
pub extern "C" fn xp_store_password_action(
    decoded_ok: bool,
    too_long: bool,
    legacy_len: usize,
    max: usize,
) -> u32 {
    if too_long {
        0
    } else if decoded_ok {
        1
    } else if legacy_len > max {
        0
    } else {
        2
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

/// # Safety
/// The native owner lends a fresh std::string, a nullable C string and
/// optional writable flags. No input or output pointer is retained.
#[no_mangle]
pub unsafe extern "C" fn xp_store_decode(
    output: *mut c_void,
    encoded: *const core::ffi::c_char,
    limit: usize,
    ok: *mut bool,
    too_long: *mut bool,
) -> bool {
    let bytes = if encoded.is_null() {
        &[]
    } else {
        core::ffi::CStr::from_ptr(encoded).to_bytes()
    };
    let decoded = codec::decode(bytes, limit, codec::Destination::Native(output));
    if let Some(flag) = ok.as_mut() {
        *flag = decoded.is_ok();
    }
    if let Some(flag) = too_long.as_mut() {
        *flag = decoded == Err(codec::Error::TooLong);
    }
    decoded.is_ok()
}

pub(crate) unsafe fn cbytes(data: *const u8) -> Bytes {
    let mut len = 0;
    while *data.add(len) != 0 {
        len += 1;
    }
    Bytes { data, len }
}
unsafe fn same(a: Bytes, b: Bytes) -> bool {
    a.len == b.len && (0..a.len).all(|i| *a.data.add(i) == *b.data.add(i))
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

/// # Safety
/// Rows and key are valid borrowed views for the call.
#[no_mangle]
pub unsafe extern "C" fn xp_store_find(rows: *const Rows, field: u32, key: Bytes) -> usize {
    let rows = &*rows;
    (0..rows.count())
        .find(|&index| same(rows.get(index, field), key))
        .unwrap_or(usize::MAX)
}

/// # Safety
/// args contains four borrowed strings. The facade owns all mutation allocations.
/// Actions: 0 recent add, 1 recent update, 2 remove by key, 4 token put.
/// Result: 0 missing/full, 1 unchanged, 2 updated, 3 inserted, 4 removed.
#[no_mangle]
pub unsafe extern "C" fn xp_store_mutate(
    rows: *const Rows,
    action: u32,
    args: *const Bytes,
) -> u32 {
    let r = &*rows;
    let index = xp_store_find(rows, 0, *args);
    match Mutation::from_abi(action) {
        Mutation::RecentAdd => {
            if index != usize::MAX {
                r.edit(RowEdit::MoveToFront, index);
                for field in 1..4 {
                    let value = *args.add(field);
                    if !same(r.get(0, field as u32), value) {
                        r.set_recent(0, field as u32, value);
                    }
                }
                MutationResult::Updated as u32
            } else {
                for field in 0..4 {
                    r.set_recent(usize::MAX, field as u32, *args.add(field));
                }
                r.edit(RowEdit::InsertFront, 0);
                if r.count() > 10 {
                    r.edit(RowEdit::Resize, 10);
                }
                MutationResult::Inserted as u32
            }
        }
        Mutation::RecentUpdate => {
            if index == usize::MAX {
                return MutationResult::Rejected as u32;
            }
            for field in 1..4 {
                r.set_recent(index, field as u32, *args.add(field));
            }
            MutationResult::Updated as u32
        }
        Mutation::Remove => {
            if index == usize::MAX {
                return MutationResult::Rejected as u32;
            }
            r.edit(RowEdit::Erase, index);
            MutationResult::Removed as u32
        }
        Mutation::TokenPut => {
            if (*args.add(1)).len == 0 {
                if index == usize::MAX {
                    return MutationResult::Unchanged as u32;
                }
                r.edit(RowEdit::Erase, index);
                return MutationResult::Removed as u32;
            }
            if index != usize::MAX {
                if (1..4).all(|f| same(r.get(index, f as u32), *args.add(f))) {
                    return MutationResult::Unchanged as u32;
                }
                for f in 1..4 {
                    r.set(index, f as u32, *args.add(f));
                }
                MutationResult::Updated as u32
            } else {
                if r.count() >= 8 {
                    r.edit(RowEdit::Erase, 0);
                }
                for f in 0..4 {
                    r.set(usize::MAX, f as u32, *args.add(f));
                }
                r.edit(RowEdit::AppendMove, 0);
                MutationResult::Inserted as u32
            }
        }
    }
}

pub(crate) unsafe fn prune(
    r: &Rows,
    mut exists: impl FnMut(usize) -> bool,
    mut move_row: impl FnMut(usize, usize),
) -> bool {
    let before = r.count();
    let mut kept = 0;
    for index in 0..before {
        if exists(index) {
            if index != kept {
                move_row(kept, index);
            }
            kept += 1;
        }
    }
    r.edit(RowEdit::Resize, kept);
    before != kept
}

#[no_mangle]
pub extern "C" fn xp_store_index_action(count: usize, index: usize, add: bool) -> bool {
    if add {
        count < 8
    } else {
        index < count
    }
}

impl StoreKind {
    fn from_abi(value: u32) -> Self {
        match value {
            0 => Self::Recent,
            2 => Self::Opds,
            4 => Self::Passphrases,
            _ => Self::Tokens,
        }
    }
}
impl Mutation {
    fn from_abi(value: u32) -> Self {
        match value {
            0 => Self::RecentAdd,
            1 => Self::RecentUpdate,
            2 => Self::Remove,
            _ => Self::TokenPut,
        }
    }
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
