//! Socket operations share the radio task with their stack runner. Polling
//! an empty socket wakes that runner, even when no packet has arrived.
//! Give the socket its own waker so that a runner wake cannot cause a
//! second socket poll. Keep deadlines on the real Embassy task waker.
use core::{
    pin::pin,
    task::{Context, Poll, RawWaker, RawWakerVTable, Waker},
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, signal::Signal};

pub struct SocketWait(Signal<CriticalSectionRawMutex, ()>);

impl SocketWait {
    pub const fn new() -> Self {
        Self(Signal::new())
    }

    /// One outstanding socket operation per signal. A late wake after
    /// cancellation can only request an extra poll of the next operation.
    pub async fn run<T>(&'static self, operation: impl Future<Output = T>) -> T {
        let waker = self.waker();
        let mut operation = pin!(operation);
        loop {
            self.0.reset();
            if let Poll::Ready(result) = operation.as_mut().poll(&mut Context::from_waker(&waker)) {
                return result;
            }
            self.0.wait().await;
        }
    }

    fn waker(&'static self) -> Waker {
        fn wake(data: *const ()) {
            // SAFETY: the sole constructor below stores a static, Sync
            // SocketWait. Neither the socket nor its buffers are referenced.
            let wait = unsafe { &*data.cast::<SocketWait>() };
            wait.0.signal(());
        }
        static TABLE: RawWakerVTable =
            RawWakerVTable::new(|p| RawWaker::new(p, &TABLE), wake, wake, |_| {});
        // SAFETY: the address remains live through every clone and wake.
        // No refcount is needed and Signal synchronizes interrupt callers.
        unsafe { Waker::new(core::ptr::from_ref(self).cast(), &TABLE) }
    }
}

impl Default for SocketWait {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::{cell::Cell, future::poll_fn};

    #[test]
    fn runner_wakes_do_not_poll_an_empty_socket_and_cancellation_is_safe() {
        static READER: SocketWait = SocketWait::new();
        let count = Cell::new(0);
        let saved = Cell::new(None);
        let mut task = Context::from_waker(Waker::noop());
        {
            let mut read = pin!(READER.run(poll_fn(|cx| {
                count.set(count.get() + 1);
                saved.set(Some(cx.waker().clone()));
                Poll::<()>::Pending
            })));
            for _ in 0..20 {
                assert!(read.as_mut().poll(&mut task).is_pending());
            }
            assert_eq!(count.get(), 1);
            saved.take().unwrap().wake();
            assert!(read.as_mut().poll(&mut task).is_pending());
            assert_eq!(count.get(), 2);
        }
        saved.take().unwrap().wake();
        let mut next = pin!(READER.run(core::future::ready(7)));
        assert_eq!(next.as_mut().poll(&mut task), Poll::Ready(7));
    }
}
