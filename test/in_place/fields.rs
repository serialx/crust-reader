// SAFETY(unsafe_code): This host fixture exclusively owns an uninitialised Box through the last write.
//! One concrete screen from xp-ffi/src/app/catalog/shell.rs:253–283.
//! Both variants write in declaration order, including the six fields of Control.
//! Keep the field types distinct. Stand-ins model the payloads, not their C3 layout.
#![allow(dead_code)]

use std::cell::{Cell, UnsafeCell};
use std::mem::MaybeUninit;

struct App;
struct ModelCell {
    state: i32,
    hits: u16,
    ready: bool,
    gate: u32,
}
struct Texts([u8; 48]);
struct Screen(u32);
struct Rows(u16);
struct Commands([usize; 8]);
struct Frame([usize; 16]);
enum Child {
    None,
    Search,
}

// The trace build gives even scalar fields a destructor. The price build
// removes the name, transcript and destructor from both initialisers.
struct Counted<T> {
    value: T,
    #[cfg(trace)]
    name: &'static str,
}

#[cfg(trace)]
impl<T> Drop for Counted<T> {
    fn drop(&mut self) {
        println!("drop {}", self.name);
    }
}

pub struct Shell {
    texts: Counted<UnsafeCell<Texts>>,
    screen: Counted<UnsafeCell<Screen>>,
    rows: Counted<UnsafeCell<Rows>>,
    control: Control,
    frame: Counted<UnsafeCell<Frame>>,
    cancel: Counted<UnsafeCell<bool>>,
    home_after_cancel: Counted<Cell<bool>>,
    last_status: Counted<Cell<i32>>,
    status_value: Counted<Cell<i32>>,
    last_redirected: Counted<Cell<bool>>,
    child: Counted<Cell<Child>>,
    in_input: Counted<Cell<bool>>,
    result: Counted<Cell<Option<bool>>>,
}

struct Control {
    app: Counted<&'static App>,
    model: Counted<ModelCell>,
    mutex: Counted<UnsafeCell<MaybeUninit<[usize; 8]>>>,
    depth: Counted<Cell<u8>>,
    commands: Counted<UnsafeCell<Commands>>,
    capacity: Counted<Cell<u16>>,
}

pub struct Inputs {
    app: &'static App,
    model: ModelCell,
    screen: Screen,
    rows: Rows,
    capacity: u16,
}

// Each destination is an unwritten field of the allocated Shell. Record
// completion after the store, never by inspecting uninitialised storage.
unsafe fn put<T>(dst: *mut Counted<T>, _name: &'static str, value: T) {
    dst.write(Counted {
        value,
        #[cfg(trace)]
        name: _name,
    });
    #[cfg(trace)]
    println!("write {_name}");
}

// Typed stand-ins for the two delegated constructors. Each must initialise
// its entire destination without failing or unwinding.
unsafe fn init_visit(dst: *mut Counted<UnsafeCell<MaybeUninit<[usize; 8]>>>) {
    put(dst, "mutex", UnsafeCell::new(MaybeUninit::new([0; 8])));
}

unsafe fn init_frame(dst: *mut Counted<UnsafeCell<Frame>>) {
    put(dst, "frame", UnsafeCell::new(Frame([0; 16])));
}

// Both forms require an exclusive, aligned, uninitialised Shell destination.
#[cfg(manual)]
#[no_mangle]
pub unsafe fn initialize(p: *mut Shell, input: Inputs) {
    put(
        &raw mut (*p).texts,
        "texts",
        UnsafeCell::new(Texts([0; 48])),
    );
    put(
        &raw mut (*p).screen,
        "screen",
        UnsafeCell::new(input.screen),
    );
    put(&raw mut (*p).rows, "rows", UnsafeCell::new(input.rows));
    put(&raw mut (*p).control.app, "app", input.app);
    put(&raw mut (*p).control.model, "model", input.model);
    init_visit(&raw mut (*p).control.mutex);
    put(&raw mut (*p).control.depth, "depth", Cell::new(0));
    put(
        &raw mut (*p).control.commands,
        "commands",
        UnsafeCell::new(Commands([0; 8])),
    );
    put(
        &raw mut (*p).control.capacity,
        "capacity",
        Cell::new(input.capacity),
    );
    init_frame(&raw mut (*p).frame);
    put(&raw mut (*p).cancel, "cancel", UnsafeCell::new(false));
    put(
        &raw mut (*p).home_after_cancel,
        "home_after_cancel",
        Cell::new(false),
    );
    put(&raw mut (*p).last_status, "last_status", Cell::new(0));
    put(&raw mut (*p).status_value, "status_value", Cell::new(0));
    put(
        &raw mut (*p).last_redirected,
        "last_redirected",
        Cell::new(false),
    );
    put(&raw mut (*p).child, "child", Cell::new(Child::None));
    put(&raw mut (*p).in_input, "in_input", Cell::new(false));
    put(&raw mut (*p).result, "result", Cell::new(None));
}

#[cfg(not(manual))]
macro_rules! fields {
    ($p:ident, $owner:ident, $($field:ident $op:tt $value:expr,)+) => {{
        // An exhaustive pattern checks names without reading *p, moving
        // any input twice or constructing a temporary Shell.
        let _ = |$owner { $($field: _,)+ }: &$owner| {};
        $(fields!(@write $p, $field $op $value);)+
    }};
    (@write $p:ident, $field:ident : $value:expr) => {
        put(&raw mut (*$p).$field, stringify!($field), $value)
    };
    (@write $p:ident, $field:ident => $init:expr) => {
        $init(&raw mut (*$p).$field)
    };
}

#[cfg(not(manual))]
#[no_mangle]
pub unsafe fn initialize(p: *mut Shell, input: Inputs) {
    fields!(p, Shell,
        texts: UnsafeCell::new(Texts([0; 48])),
        screen: UnsafeCell::new(input.screen),
        rows: UnsafeCell::new(input.rows),
        control => |control: *mut Control| {
            fields!(control, Control,
                app: input.app,
                model: input.model,
                mutex => init_visit,
                depth: Cell::new(0),
                commands: UnsafeCell::new(Commands([0; 8])),
                capacity: Cell::new(input.capacity),
            );
        },
        frame => init_frame,
        cancel: UnsafeCell::new(false),
        home_after_cancel: Cell::new(false),
        last_status: Cell::new(0),
        status_value: Cell::new(0),
        last_redirected: Cell::new(false),
        child: Cell::new(Child::None),
        in_input: Cell::new(false),
        result: Cell::new(None),
    );
}

#[cfg(trace)]
fn request(accept: bool) -> Option<Box<MaybeUninit<Shell>>> {
    println!("request");
    accept.then(Box::<Shell>::new_uninit)
}

#[cfg(trace)]
fn create(accept: bool, input: Inputs) -> Option<Box<Shell>> {
    let mut storage = request(accept)?;
    // SAFETY: one unique allocation, all fields written before publication.
    unsafe {
        initialize(storage.as_mut_ptr(), input);
        Some(storage.assume_init())
    }
}

#[cfg(trace)]
fn main() {
    for accept in [false, true] {
        let input = Inputs {
            app: &App,
            model: ModelCell {
                state: -1,
                hits: 0,
                ready: false,
                gate: 0,
            },
            screen: Screen(1),
            rows: Rows(2),
            capacity: 3,
        };
        match create(accept, input) {
            None => println!("refused"),
            Some(owner) => {
                println!("ready");
                drop(owner);
                println!("done");
            }
        }
    }
}
