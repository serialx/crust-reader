// SAFETY(unsafe_code): The host recorder borrows each span only until the synchronous call returns.
// Included in app/wifi.rs in the disposable host tree. Exercise the actual NET
// clock flag, the saved-list owner and the Home / Library row views.
#[no_mangle]
pub extern "C" fn oracle_readers(
    books: bool,
    sink: extern "C" fn(u32, usize, usize, *const u8, usize),
) {
    use crate::settings::{recent, wifi};
    use xp_ui::network::{wifi_owner::Credentials, wifi_resources::Error};

    let send = |kind, index, flag, bytes: &[u8]| {
        sink(kind, index, flag, bytes.as_ptr(), bytes.len());
    };
    if books {
        let mut n = 0;
        recent::visit(|fields| {
            for (j, b) in fields.into_iter().enumerate() {
                sink(1, n, j, b.data, b.len);
            }
            n += 1;
            true
        });
        for i in 0..=recent::count() {
            if let Some(fields) = recent::row_fields(i) {
                for (j, b) in fields.into_iter().enumerate() {
                    sink(2, i, j, b.data, b.len);
                }
            }
            if let Some((hash, _)) = recent::identity(i) {
                send(3, i, 0, &hash.to_le_bytes());
            }
        }
        return;
    }

    let error = |e| match e {
        Error::Capacity => send(4, 0, 0, &[]),
        Error::Allocation(n) => send(4, 1, n, &[]),
    };
    send(5, 0, NativeHost::clock_synced() as usize, &[]);
    match wifi::summaries() {
        Ok(rows) => {
            for (i, r) in rows.iter().enumerate() {
                let flags = r.has_password as usize | ((r.last_connected as usize) << 1);
                send(6, i, flags, &r.ssid);
            }
        }
        Err(e) => error(e),
    }
    for key in [None, Some(b"fixture".as_slice()), Some(b"absent")] {
        match Store::lookup(key) {
            Ok(Some(row)) => {
                send(7, 0, 0, &row.ssid);
                send(7, 1, 0, &row.password);
            }
            Ok(None) => send(7, 2, 0, &[]),
            Err(e) => error(e),
        }
    }
    for i in 0..=Store::count() as usize {
        for password in [false, true] {
            if let Some(row) = wifi::at(i, password) {
                send(8, i, 0, &row.ssid);
                send(8, i, 1, &row.password);
            } else {
                send(9, i, password as usize, &[]);
            }
        }
    }
    NativeHost::mark_clock_synced();
    send(5, 1, NativeHost::clock_synced() as usize, &[]);
}
