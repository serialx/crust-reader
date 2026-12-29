use super::abi;
use core::cell::{Cell, UnsafeCell};

struct Control {
    borrowed: Cell<bool>,
    #[cfg(not(crust_shipping))]
    runtime: &'static abi::Runtime,
}

impl Control {
    fn new(_runtime: &'static abi::Runtime) -> Self {
        Self {
            borrowed: Cell::new(false),
            #[cfg(not(crust_shipping))]
            runtime: _runtime,
        }
    }

    #[inline(always)]
    fn claim(&self) -> Reset<'_> {
        assert!(!self.borrowed.replace(true), "nested model borrow");
        Reset(&self.borrowed)
    }
}

struct Reset<'a>(&'a Cell<bool>);

impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

/// Only fixed state copies and arithmetic run inside this model critical section.
pub struct ModelCell<T> {
    value: UnsafeCell<T>,
    control: Control,
}

impl<T> ModelCell<T> {
    pub fn new(value: T, runtime: &'static abi::Runtime) -> Self {
        Self {
            value: UnsafeCell::new(value),
            control: Control::new(runtime),
        }
    }

    /// # Safety
    /// `out` is writable, uninitialized storage. `initialize` must initialize
    /// every field of T without failing or unwinding.
    pub unsafe fn initialize(
        out: *mut Self,
        runtime: &'static abi::Runtime,
        initialize: impl FnOnce(*mut T),
    ) {
        initialize(core::ptr::addr_of_mut!((*out).value).cast::<T>());
        core::ptr::addr_of_mut!((*out).control).write(Control::new(runtime));
    }

    /// Panics if this cell is already borrowed by the current task.
    pub fn with<R>(&self, apply: impl FnOnce(&mut T) -> R) -> R {
        #[cfg(crust_shipping)]
        let _guard = crust_platform::model_lock();
        #[cfg(not(crust_shipping))]
        let _guard = {
            struct Guard(&'static abi::Runtime);
            impl Drop for Guard {
                fn drop(&mut self) {
                    // SAFETY: this guard owns the matching lock on this runtime.
                    unsafe { (self.0.model_unlock)() };
                }
            }
            let runtime = self.control.runtime;
            // SAFETY: the runtime supplies the paired model callbacks for its lifetime.
            unsafe { (runtime.model_lock)() };
            Guard(runtime)
        };
        let _reset = self.control.claim();
        // SAFETY: the lock serializes tasks. Nested calls stop at claim before forming
        // a reference. Reset drops after apply (including on unwind) and before unlock.
        apply(unsafe { &mut *self.value.get() })
    }
}
