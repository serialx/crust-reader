// SAFETY(unsafe_code): single-threaded fixture uses static callbacks and initializes its own stack slot.
use std::cell::Cell;
use std::mem::MaybeUninit;
use std::panic::{catch_unwind, AssertUnwindSafe};

mod abi {
    pub struct Runtime {
        pub model_lock: unsafe extern "C" fn(),
        pub model_unlock: unsafe extern "C" fn(),
    }
}

mod sync {
    include!("../../../crates/xp-ffi/src/app/sync.rs");

    // Check rejection without holding any reference to the payload first.
    pub fn claimed(model: &ModelCell<u8>, run: impl FnOnce()) {
        let _reset = model.control.claim();
        run();
    }
}
use sync::ModelCell;

thread_local! {
    static DEPTH: Cell<usize> = const { Cell::new(0) };
}

extern "C" fn take() {
    DEPTH.set(DEPTH.get() + 1);
}

extern "C" fn give() {
    DEPTH.set(DEPTH.get() - 1);
}

static RUNTIME: abi::Runtime = abi::Runtime {
    model_lock: take,
    model_unlock: give,
};

#[test]
fn same_cell_stops_before_inner_body_and_resets_on_unwind() {
    let model = ModelCell::new(1, &RUNTIME);
    let entered = Cell::new(false);
    let reject = || {
        let depth = DEPTH.get();
        let result = catch_unwind(AssertUnwindSafe(|| model.with(|_| entered.set(true))));
        assert!(!entered.get());
        assert_eq!(DEPTH.get(), depth);
        assert_eq!(
            result.unwrap_err().downcast_ref::<&str>(),
            Some(&"nested model borrow")
        );
    };
    sync::claimed(&model, reject);
    let result = catch_unwind(AssertUnwindSafe(|| {
        model.with(|outer| {
            *outer = 2;
            reject();
            // Catching the panic must not release the outer claim.
            reject();
            assert_eq!(*outer, 2);
            panic!("unwind outer");
        });
    }));
    assert_eq!(
        result.unwrap_err().downcast_ref::<&str>(),
        Some(&"unwind outer")
    );
    assert_eq!(DEPTH.get(), 0);
    assert_eq!(model.with(|value| *value), 2);
    assert_eq!(DEPTH.get(), 0);
}

#[test]
fn different_cells_nest_with_both_constructors() {
    let mut slot = MaybeUninit::uninit();
    // SAFETY: slot is fresh storage and the initializer writes the whole byte.
    unsafe {
        ModelCell::initialize(slot.as_mut_ptr(), &RUNTIME, |p: *mut u8| p.write(7));
    }
    // SAFETY: initialize just wrote the value and control fields.
    let first = unsafe { slot.assume_init() };
    let second = ModelCell::new(3u8, &RUNTIME);
    first.with(|left| {
        second.with(|right| {
            assert_eq!(DEPTH.get(), 2);
            *left += *right;
        });
        assert_eq!(DEPTH.get(), 1);
    });
    assert_eq!(first.with(|value| *value), 10);
    assert_eq!(DEPTH.get(), 0);
}
