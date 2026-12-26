// SAFETY(unsafe_code): Only host fixtures call these visitors. They borrow
// byte spans synchronously and do not mutate the store from callbacks.
#[export_name = "xp_wifi_store_load"]
pub extern "C" fn fixture_load() -> bool {
    xp_wifi_store_load()
}

type Visitor = unsafe extern "C" fn(*mut c_void, Bytes, Bytes);
#[export_name = "xp_wifi_store_count"]
pub extern "C" fn fixture_count() -> usize {
    xp_wifi_store_count()
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_find(key: Bytes, ctx: *mut c_void, visit: Visitor) -> bool {
    with_rows(|s| {
        let Some(i) = s.find(slice(key)) else {
            return false;
        };
        let r = &s.rows[i];
        visit(ctx, bytes(&r.ssid), bytes(&r.password));
        true
    })
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_at(i: usize, ctx: *mut c_void, visit: Visitor) -> bool {
    with_rows(|s| {
        let Some(r) = s.rows.get(i) else { return false };
        visit(ctx, bytes(&r.ssid), bytes(&r.password));
        true
    })
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_last(ctx: *mut c_void, visit: Visitor) {
    with_rows(|s| visit(ctx, bytes(&s.last), bytes(&[])))
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_add(key: Bytes, pass: Bytes) -> bool {
    add(slice(key), slice(pass))
}
#[no_mangle]
pub unsafe extern "C" fn xp_wifi_store_remove(key: Bytes) -> bool {
    remove(slice(key))
}

// Exercise the same snapshots as the other stores in the host differential oracle.
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_read(json: &JsonOps) -> bool {
    let Ok((next, _)) = parse(json) else {
        return false;
    };
    with_rows(|s| *s = next);
    true
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_emit(json: &JsonOps) {
    assert!(emit(json));
}
#[no_mangle]
pub extern "C" fn xp_test_wifi_save() -> bool {
    save()
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_last(ssid: Bytes) {
    Store::last(slice(ssid))
}

// The web transcript harness injects failures before mutation and owns no SD.
type Observer = unsafe extern "C" fn(Bytes, bool) -> bool;
fn test_mutation(key: &[u8], add: bool) -> bool {
    with_rows(|s| s.observer).is_none_or(|f| unsafe { f(bytes(key), add) })
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_reset(observer: Option<Observer>) {
    with_rows(|s| {
        s.observer = observer;
        s.rows = Vec::new();
        s.last = Vec::new();
    });
}
#[no_mangle]
pub unsafe extern "C" fn xp_test_wifi_seed(key: Bytes, password: Bytes) {
    with_rows(|s| {
        s.rows.push(Credential {
            ssid: slice(key).to_vec(),
            password: slice(password).to_vec(),
        })
    });
}
