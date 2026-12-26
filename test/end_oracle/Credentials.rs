// SAFETY(unsafe_code): Synchronous host callbacks operate on a single fake card.
// Only JSON conversion, String and card operations are simulated. Keep the
// live startup transaction, mutex lifetime and decision to save on upgrade.
use core::sync::atomic::Ordering::Relaxed;
static BLOCKED: AtomicBool = AtomicBool::new(false);
#[repr(u32)]
#[derive(Clone, Copy)]
enum StoreKind {
    Opds = 2,
    Tokens = 3,
    Passphrases = 4,
}
mod browser {
    pub struct Text;
    impl Text {
        pub fn with<T>(f: impl FnOnce(()) -> T) -> T {
            f(())
        }
    }
}
fn read_credentials(kind: StoreKind, _: ()) -> Option<bool> {
    match test_migration(kind as u32) {
        -1 => None,
        n => Some(n != 0),
    }
}
fn write_credentials(kind: StoreKind, _: ()) -> bool {
    test_rewrite(kind as u32)
}
