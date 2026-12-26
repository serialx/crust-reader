// SAFETY(unsafe_code): All native borrows stay in the host ABI. This fixture forbids unsafe operations.
#[forbid(unsafe_code)]
mod fixture {
    // Test-only actions from CredentialStores.h. Live readers and writers operate
    // on the boot owner. Only the retired add method requires native copy growth.
    use super::*;

    #[repr(u32)]
    pub(super) enum Action {
        Save,
        Read,
        Emit,
        Count,
        Field,
        Erase,
        Change,
        Find,
        Token,
    }

    pub(super) fn run<'a>(
        op: Action,
        k: StoreKind,
        i: usize,
        f: usize,
        doc: Option<&JsonOps>,
        field: impl Fn(usize) -> &'a [u8],
        copy: impl FnOnce(TextPtr, usize, usize) -> TextPtr,
    ) -> Bytes {
        let slot = UnsafeCell::new(MaybeUninit::uninit());
        let boot = || Boot {
            row: Pending::new(k, &slot),
            encoded: ptr::null_mut(),
        };
        let len = match op {
            Action::Save => usize::from(k.save()),
            Action::Read => usize::from(k.parse(doc.unwrap())),
            Action::Emit => {
                k.emit(doc.unwrap());
                0
            }
            Action::Count => k.count(),
            Action::Field => {
                assert!(i < k.count() && f < k.width());
                return k.field(i, f);
            }
            Action::Erase => {
                k.erase(i);
                0
            }
            Action::Find => (&boot() as &dyn Rows).find(field(0)).unwrap_or(usize::MAX),
            Action::Token => usize::from(
                (&mut boot() as &mut dyn Rows).change_token(core::array::from_fn(field)),
            ),
            Action::Change => {
                if matches!(k, StoreKind::Opds) && i == usize::MAX {
                    let n = k.count();
                    let cap = k.block().capacity.load(Relaxed);
                    let grow = if n == cap { (n * 2).max(1) } else { 0 };
                    let next = copy(k.data(), n, grow);
                    k.block().data.store(next, Relaxed);
                    k.block().capacity.store(cap.max(grow), Relaxed);
                    k.len().store(n + 1, Relaxed);
                } else {
                    let mut pending = Pending::new(k, &slot);
                    for index in 0..k.width() {
                        pending.set(i, index, field(index))
                    }
                    if i == usize::MAX {
                        pending.append()
                    }
                }
                0
            }
        };
        Bytes {
            data: ptr::null(),
            len,
        }
    }

    pub(super) fn read_tokens(key: &[u8], visit: impl Fn(u32, &[u8])) -> bool {
        let Some(values) = tokens(key) else {
            return false;
        };
        for (i, value) in values.iter().enumerate() {
            visit(i as u32, value);
        }
        true
    }

    pub(super) fn identity(id: &[u8], private: &[u8], visit: Option<impl Fn(u32, Bytes)>) -> bool {
        device(|d| {
            d.id.clear();
            d.id.extend_from_slice(id);
            d.private.clear();
            d.private.extend_from_slice(private);
            let Some(visit) = visit else { return d.save() };
            let ok = d.load();
            visit(0, span(&d.id));
            visit(1, span(&d.private));
            ok
        })
    }
}
