extern crate alloc;

use alloc::boxed::Box;
use core::cell::Cell;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Phase {
    Idle,
    Shared,
    Exclusive,
}

/// # Safety
/// Calls must serialize access to one persistent phase and invoke the action once.
/// Unlock must publish the phase before a later caller acquires it.
pub unsafe trait Gate {
    fn with<R>(&self, action: impl FnOnce(&mut Phase) -> R) -> R;
}

pub struct Service<S, G: Gate> {
    owner: Cell<Option<Box<S>>>,
    busy: G,
}

struct Lease<'a, G: Gate>(&'a G);
impl<G: Gate> Drop for Lease<'_, G> {
    fn drop(&mut self) {
        self.0.with(|phase| *phase = Phase::Idle);
    }
}

pub struct Operation<'a, S, G: Gate> {
    service: &'a Service<S, G>,
    _lease: Lease<'a, G>,
}

struct SharedOnDrop<'a, S, G: Gate> {
    service: &'a Service<S, G>,
    owner: Option<Box<S>>,
}
impl<S, G: Gate> Drop for SharedOnDrop<'_, S, G> {
    fn drop(&mut self) {
        // Restore the same allocation before admitting readers, including on unwind.
        self.service.owner.set(self.owner.take());
        self.service.busy.with(|phase| *phase = Phase::Shared);
    }
}

impl<S, G: Gate> Operation<'_, S, G> {
    /// Caller acquires its render guard before entering this exclusive phase.
    pub fn update<R>(&mut self, action: impl FnOnce(&mut S) -> R) -> R {
        self.service.busy.with(|phase| *phase = Phase::Exclusive);
        // The transition waited for metadata readers. Only this lease can take the box.
        let mut guard = SharedOnDrop {
            service: self.service,
            owner: self.service.owner.take(),
        };
        let owner = guard
            .owner
            .as_deref_mut()
            .expect("installed clipping owner");
        action(owner)
    }

    fn owner(&self) -> Option<&S> {
        // SAFETY: our shared lease excludes installation and reset. Taking the box
        // for update needs a mutable borrow of this operation, excluding this loan.
        unsafe { &*self.service.owner.as_ptr() }.as_deref()
    }

    /// Physical I/O may run here while metadata readers share the committed owner.
    pub fn read<R>(&self, action: impl FnOnce(&S) -> R) -> R {
        action(self.owner().expect("installed clipping owner"))
    }
}

impl<S, G: Gate> Service<S, G> {
    #[cfg(feature = "app-test")]
    pub fn reset_fixture(&self) -> bool {
        let Some(_lease) = self.lease(Phase::Exclusive) else {
            return false;
        };
        self.owner.set(None);
        true
    }

    pub fn new(busy: G) -> Self {
        Self {
            owner: Cell::new(None),
            busy,
        }
    }

    fn lease(&self, next: Phase) -> Option<Lease<'_, G>> {
        self.busy.with(|phase| {
            if *phase != Phase::Idle {
                return None;
            }
            *phase = next;
            Some(Lease(&self.busy))
        })
    }

    pub fn install(&self, create: impl FnOnce() -> Option<Box<S>>) -> bool {
        let Some(_lease) = self.lease(Phase::Exclusive) else {
            return false;
        };
        if let Some(owner) = self.owner.take() {
            self.owner.set(Some(owner));
            return true;
        }
        let owner = create();
        let installed = owner.is_some();
        self.owner.set(owner);
        installed
    }

    pub fn with<R>(&self, action: impl FnOnce(&mut S) -> R) -> Option<R> {
        Some(self.operation()?.update(action))
    }

    pub fn operation(&self) -> Option<Operation<'_, S, G>> {
        let operation = Operation {
            service: self,
            _lease: self.lease(Phase::Shared)?,
        };
        operation.owner()?;
        Some(operation)
    }

    /// Fixed metadata copies only: no allocation, physical callback or reentry.
    pub fn read<R>(&self, action: impl FnOnce(&S) -> R) -> Option<R> {
        self.busy.with(|phase| {
            if *phase == Phase::Exclusive {
                return None;
            }
            // SAFETY: the gate prevents entry into Exclusive during this callback.
            let owner = unsafe { &*self.owner.as_ptr() }.as_deref()?;
            Some(action(owner))
        })
    }
}
