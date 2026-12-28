use super::abi;
use core::cell::UnsafeCell;

/// Only fixed state copies and arithmetic run inside this model critical section.
pub struct ModelCell<T> {
    value: UnsafeCell<T>,
    runtime: &'static abi::Runtime,
}

impl<T> ModelCell<T> {
    pub fn new(value: T, runtime: &'static abi::Runtime) -> Self {
        Self {
            value: UnsafeCell::new(value),
            runtime,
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
        core::ptr::addr_of_mut!((*out).runtime).write(runtime);
    }

    pub fn with<R>(&self, apply: impl FnOnce(&mut T) -> R) -> R {
        #[cfg(crust_shipping)]
        let _guard = crust_platform::model_lock();
        #[cfg(not(crust_shipping))]
        let _guard = {
            struct Guard(&'static abi::Runtime);
            impl Drop for Guard {
                fn drop(&mut self) {
                    unsafe { (self.0.model_unlock)() };
                }
            }
            unsafe { (self.runtime.model_lock)() };
            Guard(self.runtime)
        };
        apply(unsafe { &mut *self.value.get() })
    }
}
