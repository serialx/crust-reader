// SAFETY(unsafe_code): Host-only adapters preserve the synchronous event ABI of the frozen fixtures.
use crate::plugin::{self, Emit, Event, Ops, Sequence, Subscriber, Var};
use core::{ffi::c_void, marker::PhantomPinned, mem::MaybeUninit, pin::pin};

// Match xp_plugin.h; the native constructors assert their size/alignment fits.
#[repr(C, align(8))]
pub struct Storage<const WORDS: usize> {
    bytes: [MaybeUninit<usize>; WORDS],
    pinned: PhantomPinned,
}
const _: () = {
    assert!(core::mem::size_of::<Storage<24>>() == 24 * core::mem::size_of::<usize>());
    assert!(core::mem::size_of::<Storage<12>>() == 12 * core::mem::size_of::<usize>());
    assert!(core::mem::align_of::<Storage<24>>() == 8);
    assert!(core::mem::align_of::<Storage<12>>() == 8);
};
impl<const WORDS: usize> Storage<WORDS> {
    fn new() -> Self {
        Self {
            bytes: [MaybeUninit::uninit(); WORDS],
            pinned: PhantomPinned,
        }
    }
}
pub type Codec = unsafe extern "C" fn(*mut Storage<24>, *mut Emit) -> *mut Sequence;
pub type Append = unsafe extern "C" fn(*mut Storage<12>, *mut c_void, *const Subscriber, *mut Ops);
#[repr(C)]
pub(crate) struct Ports {
    pub subscribers: unsafe extern "C" fn() -> *const Subscriber,
    pub codec: Codec,
    pub append: Append,
}
struct Bridge {
    native: Emit,
    append: Append,
}

// The codec context stays native; only append crosses into the Rust file owner.
macro_rules! forward {
    ($name:ident($($arg:ident: $ty:ty),*) -> $ret:ty) => {
        unsafe extern "C" fn $name(ctx: *mut c_void, $($arg: $ty),*) -> $ret {
            let b = &*ctx.cast::<Bridge>();
            (b.native.$name)(b.native.ctx, $($arg),*)
        }
    };
}
forward!(random() -> u32);
forward!(time() -> i64);
forward!(bytes(part: plugin::Span) -> bool);
forward!(oversize(size: usize) -> ());
unsafe extern "C" fn append(ctx: *mut c_void, subscriber: *const Subscriber, size: usize) {
    let b = &*ctx.cast::<Bridge>();
    let mut storage = pin!(Storage::<12>::new());
    // Construct only after pinning; destroy before the backing storage leaves scope.
    let storage = storage.as_mut().get_unchecked_mut() as *mut _;
    let mut ops = MaybeUninit::uninit();
    (b.append)(storage, b.native.ctx, subscriber, ops.as_mut_ptr());
    plugin::xp_plugin_append(ops.as_ptr(), size);
    (b.append)(storage, b.native.ctx, subscriber, core::ptr::null_mut());
}

#[inline(never)]
pub(crate) unsafe fn emit(ports: &Ports, event: Event, vars: &[Var]) {
    let event = event as u32;
    let table = (ports.subscribers)().cast();
    if !plugin::xp_plugin_any(table, event) {
        return;
    }
    let mut storage = pin!(Storage::<24>::new());
    let storage = storage.as_mut().get_unchecked_mut() as *mut _;
    let mut native = MaybeUninit::<Emit>::uninit();
    let sequence = (ports.codec)(storage, native.as_mut_ptr());
    // Native deliberately leaves append null. Fill it before forming a Rust Emit.
    core::ptr::addr_of_mut!((*native.as_mut_ptr()).append).write(append);
    let mut bridge = Bridge {
        native: native.assume_init(),
        append: ports.append,
    };
    let ops = Emit {
        ctx: (&mut bridge as *mut Bridge).cast(),
        random,
        time,
        bytes,
        append,
        oversize,
    };
    plugin::xp_plugin_emit(table, sequence, event, vars.as_ptr(), vars.len(), &ops);
    (ports.codec)(storage, core::ptr::null_mut());
}
