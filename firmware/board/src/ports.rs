//! Attachment points independent of chip and executor.
use embassy_sync::{
    blocking_mutex::raw::RawMutex,
    mutex::{MappedMutexGuard, Mutex, MutexGuard, TryLockError},
};

/// A running controller owns its lease through shutdown. On a switch the
/// owner drops the sockets, device and controller before returning the lease.
pub struct Radios<M: RawMutex, W, B>(Mutex<M, (W, B)>);

impl<M: RawMutex, W, B> Radios<M, W, B> {
    pub const fn new(wifi: W, bluetooth: B) -> Self {
        Self(Mutex::new((wifi, bluetooth)))
    }
    pub async fn wifi(&self) -> MappedMutexGuard<'_, M, W> {
        MutexGuard::map(self.0.lock().await, |p| &mut p.0)
    }
    pub async fn bluetooth(&self) -> MappedMutexGuard<'_, M, B> {
        MutexGuard::map(self.0.lock().await, |p| &mut p.1)
    }
    pub fn try_wifi(&self) -> Result<MappedMutexGuard<'_, M, W>, TryLockError> {
        Ok(MutexGuard::map(self.0.try_lock()?, |p| &mut p.0))
    }
    pub fn try_bluetooth(&self) -> Result<MappedMutexGuard<'_, M, B>, TryLockError> {
        Ok(MutexGuard::map(self.0.try_lock()?, |p| &mut p.1))
    }
}

/// Radio services must finish before the clock, rails or SD bus disappear.
/// Returning an error leaves ownership with the caller, which can retry.
pub trait Shutdown {
    type Error;
    fn stop(&mut self) -> impl Future<Output = Result<(), Self::Error>>;
}

/// The power owner runs only after guest rendering and storage have drained.
/// A successful hardware transition never returns.
pub trait Sleep {
    type Error;
    fn enter(
        &mut self,
        held: bool,
    ) -> impl Future<Output = Result<core::convert::Infallible, Self::Error>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use embassy_sync::blocking_mutex::raw::NoopRawMutex;
    #[test]
    fn release_before_switch() {
        let radio = Radios::<NoopRawMutex, _, _>::new(0, 1);
        let mut wifi = radio.try_wifi().unwrap();
        *wifi = 3;
        assert!(radio.try_bluetooth().is_err());
        drop(wifi);
        let bt = radio.try_bluetooth().unwrap();
        assert_eq!(*bt, 1);
        assert!(radio.try_wifi().is_err());
        drop(bt);
        assert_eq!(*radio.try_wifi().unwrap(), 3);
    }
}
