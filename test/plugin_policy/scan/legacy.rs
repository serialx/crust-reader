// SAFETY(unsafe_code): J5G callback ABI for the frozen host policy oracles only.
use super::*;
#[repr(C)]
pub struct Subscriptions {
    pub(crate) ctx: *mut c_void,
    pub(crate) count: unsafe extern "C" fn(*mut c_void) -> usize,
    pub(crate) device: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    pub(crate) name: unsafe extern "C" fn(*mut c_void, usize) -> Span,
    pub(crate) dir: unsafe extern "C" fn(*mut c_void, usize) -> Span,
    pub(crate) read: unsafe extern "C" fn(*mut c_void, usize) -> Span,
    pub(crate) release: unsafe extern "C" fn(*mut c_void),
    pub(crate) diagnostic: Option<unsafe extern "C" fn(*mut c_void, u32, usize, usize, Span)>,
}
/// # Safety
/// table points to eight writable subscribers. Callbacks borrow ctx synchronously;
/// name/dir spans remain valid through the current iteration.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_subscriptions(
    table: *mut [Subscriber; MAX_EVENT_PLUGINS],
    ops: *const Subscriptions,
) {
    let mut memory = false;
    let s = &*ops;
    let table = &mut *table;
    table.fill(EMPTY_SUB);
    let mut slot = 0;
    for i in 0..(s.count)(s.ctx) {
        if !(s.device)(s.ctx, i) {
            continue;
        }
        if slot == table.len() {
            s.diagnostic(SubscriptionDiagnostic::Full, i, 0, Span::new(&[]));
            break;
        }
        let name = (s.name)(s.ctx, i).bytes();
        let dir = (s.dir)(s.ctx, i).bytes();
        if name.len() >= SUB_NAME_BYTES || dir.len() >= SUB_DIR_BYTES {
            s.diagnostic(SubscriptionDiagnostic::Long, i, 0, Span::new(&[]));
            continue;
        }
        let raw = (s.read)(s.ctx, i);
        let mask = decode_subscriber(
            &mut table[slot],
            name,
            dir,
            raw.bytes(),
            &mut memory,
            &mut |event, key| s.diagnostic(event, i, 0, Span::new(key)),
        );
        (s.release)(s.ctx);
        if mask == 0 {
            continue;
        }
        slot += 1;
        s.diagnostic(
            SubscriptionDiagnostic::Added,
            i,
            usize::from(mask),
            Span::new(&[]),
        );
    }
}

impl Subscriptions {
    unsafe fn diagnostic(
        &self,
        event: SubscriptionDiagnostic,
        index: usize,
        value: usize,
        key: Span,
    ) {
        if let Some(callback) = self.diagnostic {
            callback(self.ctx, event as u32, index, value, key);
        }
    }
}

#[repr(C)]
pub struct Locations {
    ctx: *mut c_void,
    root: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    next: unsafe extern "C" fn(*mut c_void) -> bool,
    directory: unsafe extern "C" fn(*mut c_void) -> bool,
    name: unsafe extern "C" fn(*mut c_void, *mut c_char, usize) -> usize,
    marker: unsafe extern "C" fn(*mut c_void, *const c_char) -> bool,
    append: unsafe extern "C" fn(*mut c_void, Span, Span, bool, bool, bool),
}
/// # Safety
/// The callbacks own the current directory iterator and output containers.
#[no_mangle]
pub unsafe extern "C" fn xp_plugin_scan(ops: *const Locations, existence: bool) -> bool {
    let s = &*ops;
    // One path holds the longest root, slash, getName buffer and marker.
    const NAME: usize = 128;
    let mut path = [0u8; ROOTS[0].to_bytes().len() + 1 + NAME + b"/manifest.json".len()];
    let mut seen = Names::default();
    if !existence && seen.0.try_reserve_exact(8).is_err() {
        return false;
    }
    for (index, root) in ROOTS.iter().enumerate() {
        if !(s.root)(s.ctx, index) {
            continue;
        }
        let root = root.to_bytes();
        path[..root.len()].copy_from_slice(root);
        path[root.len()] = b'/';
        let start = root.len() + 1;
        while (s.next)(s.ctx) {
            if !(s.directory)(s.ctx) {
                continue;
            }
            let len = (s.name)(s.ctx, path[start..].as_mut_ptr().cast(), NAME);
            if len == 0 || len >= NAME || path[start] == b'.' {
                continue;
            }
            let end = start + len;
            // Even a folder without markers shadows later roots.
            if !existence {
                match seen.claim(&path[start..end]) {
                    Ok(true) => (),
                    Ok(false) => continue,
                    Err(_) => return false,
                }
            }
            let mut marker = |tail: &CStr| {
                let tail = tail.to_bytes_with_nul();
                path[end..end + tail.len()].copy_from_slice(tail);
                (s.marker)(s.ctx, path.as_ptr().cast())
            };
            let js = marker(c"/plugin.js");
            if existence && js {
                return true;
            }
            let device = marker(c"/device.json");
            if existence && device {
                return true;
            }
            let manifest = marker(c"/manifest.json");
            if existence && manifest {
                return true;
            }
            if js || device || manifest {
                (s.append)(
                    s.ctx,
                    Span::new(&path[start..end]),
                    Span::new(&path[..end]),
                    js,
                    device,
                    manifest,
                );
            }
        }
    }
    false
}

pub(crate) fn report(event: SubscriptionDiagnostic, name: &CStr, key: &[u8], mask: u8) {
    unsafe extern "C" {
        fn xp_test_subscription(event: u32, name: Span, key: Span, mask: u8);
    }
    // SAFETY: the host copies each borrowed slice synchronously.
    unsafe {
        xp_test_subscription(
            event as u32,
            Span::new(name.to_bytes()),
            Span::new(key),
            mask,
        )
    }
}

// Drive the Rust owner over the same HAL and allocator as the native oracle.
// The limits fixture deliberately decouples name and directory lengths.
#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn xp_test_scan(
    flow: u8,
    enabled: bool,
    row: extern "C" fn(Span, Span, bool, bool, bool),
) -> i32 {
    use scan::List;
    match flow {
        0 => return i32::from(scan::installed()),
        1 => scan::refresh(enabled),
        2 => {
            let Some(mut list) = crate::css::boxed(List::default()) else {
                return 503;
            };
            if list.load(enabled).is_err() {
                return 503;
            }
            for i in 0..list.entries().len() {
                let e = list.web_entry(i);
                row(
                    Span::new(e.name()),
                    Span::new(e.dir()),
                    e.js,
                    e.device,
                    e.manifest,
                );
            }
        }
        4 => {
            let mut list = List::default();
            if list.scan(false).is_err() {
                return -1;
            }
            for e in list.entries() {
                row(
                    Span::new(e.name()),
                    Span::new(e.dir()),
                    e.js,
                    e.device,
                    e.manifest,
                );
            }
        }
        5 => {
            // SAFETY: the single-threaded host fixture owns the writable table.
            let table = unsafe { &mut *drain::xp_event_table().cast_mut() };
            scan::subscribe(
                [(c"short", &[b'd'; 63][..]), (c"long", &[b'd'; 64][..])].into_iter(),
                table,
            );
        }
        _ => return -1,
    }
    0
}

#[cfg(not(test))]
#[no_mangle]
pub extern "C" fn xp_test_reserve_size() -> usize {
    core::mem::size_of::<scan::Entry>() * 8
}
