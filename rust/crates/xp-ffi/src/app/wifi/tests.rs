use super::super::{keyboard_tests as kb, Owner, Target, APP};
use super::*;
use core::ptr;
use std::{cell::RefCell, vec, vec::Vec};
use xp_ui::{
    app::Services as _,
    network::{
        wifi_physical::{Bytes, Diagnostic},
        wifi_view,
    },
    scene::Rect,
};
struct State {
    fail_mutex: bool,
    fail_owner: bool,
    resource: bool,
    input: Input,
    long: Option<(i32, i32)>,
    scan: i32,
    connection: i32,
    events: Vec<&'static str>,
    received: usize,
    connects: Vec<(Vec<u8>, Vec<u8>)>,
}
impl Default for State {
    fn default() -> Self {
        Self {
            fail_mutex: false,
            fail_owner: false,
            resource: false,
            input: Input::default(),
            long: None,
            scan: -1,
            connection: 0,
            events: Vec::new(),
            received: 0,
            connects: Vec::new(),
        }
    }
}
std::thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}
fn state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}
fn event(e: &'static str) {
    state(|s| s.events.push(e));
}
pub(super) fn allocate_owner(layout: core::alloc::Layout) -> *mut u8 {
    if state(|s| core::mem::take(&mut s.fail_owner)) {
        ptr::null_mut()
    } else {
        unsafe { std::alloc::alloc(layout) }
    }
}
pub(crate) unsafe extern "C" fn now() -> u32 {
    1000
}
pub(crate) unsafe extern "C" fn delay(ms: u32) {
    assert_eq!(ms, 100);
    event("delay");
}
pub(crate) unsafe extern "C" fn input_snapshot(out: *mut Input) {
    event("input");
    unsafe { out.write(state(|s| s.input)) };
}
pub(crate) unsafe extern "C" fn long_point(kind: u8, x: *mut i32, y: *mut i32) -> u8 {
    assert_eq!(kind, 0);
    event("long");
    if let Some((tx, ty)) = state(|s| s.long.take()) {
        unsafe {
            x.write(tx);
            y.write(ty)
        };
        1
    } else {
        0
    }
}
pub(super) fn received(target: NonNull<Wifi>, text: Option<&[u8]>) {
    kb::wifi_received(text);
    let app = app().unwrap();
    assert!(matches!(app.signals.with(|s|s.target),Some(Target::Wifi(p))if p==target));
    assert!(matches!(app.navigation.current(),Some(Target::Wifi(p))if p==target));
    state(|s| s.received += 1);
    event("keyboard_deliver");
}
macro_rules! c{($($name:ident:$ty:ty),*;$ret:ty;$body:expr)=>{{unsafe extern "C" fn callback($($name:$ty),*)->$ret{let body:fn($($ty),*)->$ret=$body;body($($name),*)}callback}};}
#[no_mangle]
static XP_WIFI_PHYSICAL: Physical = Physical {
    resource_lock: c!(a:*mut c_void,b:u8;();|_,take|state(|s|{if take!=0{assert!(!s.resource);s.resource=true;}else{assert!(s.resource);s.resource=false;}})),
    screen_facts: c!(a:*mut c_void,b:*mut wifi_view::Layout;();|_,out|{let mut l=wifi_view::Layout::default();let r=Rect{x:0,y:0,w:480,h:800};l.base.safe=r;l.base.list.screen=r;l.base.list.area=r;l.base.list.row_height=40;l.base.header_height=40;l.base.tab_height=24;l.base.spacing=8;unsafe{out.write(l)};}),
    read_mac: c!(a:*mut u8;i32;|out|{unsafe{ptr::write_bytes(out,0,6)};0}),
    station_mode: c!(;();||event("station")),
    disconnect: c!(;();||event("disconnect")),
    scan_begin: c!(;();||{event("scan");state(|s|s.scan= -1)}),
    scan_complete: c!(;i32;||state(|s|s.scan)),
    scan_ssid: c!(a:u32,b:*mut core::ffi::c_char;();|_,_|panic!("scan row")),
    scan_rssi: c!(a:u32;i32;|_|panic!("scan RSSI")),
    scan_encrypted: c!(a:u32;u8;|_|panic!("scan encryption")),
    scan_delete: c!(;();||{event("delete");state(|s|s.scan= -2)}),
    connect: c!(a:*const core::ffi::c_char,b:*const core::ffi::c_char,c:u8;();|ssid,password,use_password|{state(|s|s.connects.push((unsafe{CStr::from_ptr(ssid)}.to_bytes().to_vec(),if use_password!=0{unsafe{CStr::from_ptr(password)}.to_bytes().to_vec()}else{Vec::new()})));}),
    connection_status: c!(;i32;||state(|s|s.connection)),
    connection_ip: c!(a:*mut core::ffi::c_char;();|out|unsafe{ptr::copy_nonoverlapping(c"192.0.2.1".as_ptr(),out,10)}),
    connected_diagnostic: c!(;();||()),
    clock_available: c!(;u8;||0),
    clock_sync: c!(;u8;||0),
    trusted_time_start: c!(;();||()),
    diagnostic: c!(a:Diagnostic,b:Bytes,c:u32;();|_,_,_|()),
};
pub(super) type Store = NativeHost;

pub(super) fn record() -> xp_ui::settings::table::record::Record {
    unreachable!("the test clock is unavailable")
}
pub(super) fn xp_wifi_mutex_create() -> *mut c_void {
    event("mutex_create");
    if state(|s| core::mem::take(&mut s.fail_mutex)) {
        return ptr::null_mut();
    }
    std::boxed::Box::into_raw(std::boxed::Box::new(0u8)).cast()
}
pub(super) fn xp_wifi_mutex_destroy(object: *mut c_void) {
    assert!(!state(|s| s.resource));
    // SAFETY: Paired with the test allocation above.
    unsafe { drop(std::boxed::Box::from_raw(object.cast::<u8>())) };
    event("mutex_drop");
}

pub(crate) unsafe extern "C" fn diagnostic(kind: u8, a: u32, b: u32) {
    assert_eq!((kind, a, b), (2, 1, 0));
    assert!(kb::wifi_locked());
    event("stack_failure");
}

#[test]
fn loan_wifi_failed_allocations_and_rejected_push_release_once_without_radio() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    kb::wifi_parent(app);
    state(|s| s.fail_mutex = true);
    assert!(for_reader().is_none());
    state(|s| s.fail_owner = true);
    assert!(for_reader().is_none());
    app.navigation
        .queue(Transition::Push(for_reader().unwrap()));
    let probe = super::super::home_test_allocator::Probe::new(core::alloc::Layout::new::<Wifi>());
    probe.fail_next();
    assert!(app.navigation.drain(app));
    assert_eq!(probe.counts().4, 1);
    assert_eq!(app.navigation.parent_count(), 0);
    app.navigation
        .queue(Transition::Push(for_reader().unwrap()));
    app.navigation.queue(Transition::None);
    assert_eq!(probe.counts(), (1, 1, 1, 0, 1));
    assert!(matches!(app.navigation.current(), Some(Target::Legacy(_))));
    assert_eq!(
        state(|s| s.events.clone()),
        vec![
            "mutex_create",
            "mutex_create",
            "mutex_drop",
            "mutex_create",
            "stack_failure",
            "mutex_drop",
            "mutex_create",
            "mutex_drop"
        ]
    );
    super::super::dialog_tests::drop_app();
}

#[test]
fn loan_wifi_cancel_during_scan_drops_after_the_last_radio_call() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    kb::wifi_parent(app);
    app.navigation
        .queue(Transition::Push(for_reader().unwrap()));
    assert!(app.navigation.drain(app));
    kb::wifi_paint(app);
    tick(
        app,
        Input {
            pressed: xp_ui::model::BACK,
            ..Input::default()
        },
    );
    assert!(matches!(app.navigation.current(), Some(Target::Legacy(_))));
    assert_eq!(
        state(|s| s.events.clone()),
        vec![
            "mutex_create",
            "store_load",
            "station",
            "disconnect",
            "delay",
            "scan",
            "input",
            "delete",
            "delete",
            "mutex_drop"
        ]
    );
    super::super::dialog_tests::drop_app();
}

#[test]
fn loan_wifi_delivers_only_cancel_status_and_drops_the_mutex_before_return() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    kb::wifi_parent(app);
    for connected in [false, true] {
        let owner = for_reader().unwrap();
        let Owner::Wifi(ref wifi) = owner else {
            unreachable!()
        };
        let target = wifi.pointer();
        assert_eq!(facts(target).prevent_sleep, 1);
        unsafe { target.as_ref() }.host().prepare_result(connected);
        app.with_result(Target::Wifi(target), |value| {
            drop(owner);
            assert_eq!(state(|s| s.events.last().copied()), Some("mutex_drop"));
            assert!(matches!(value, super::super::ActivityResult::LoanWifi(cancelled) if cancelled != connected));
        });
    }
    super::super::dialog_tests::drop_app();
}

#[test]
fn failed_auth_picker_allocation_leaves_the_parent_active() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    kb::wifi_parent(app);
    state(|s| s.fail_owner = true);
    assert!(!push_wifi(Child::Auth));
    assert_eq!(
        app.navigation.pending_kind(),
        crate::app::TransitionKind::None
    );
    assert!(matches!(app.navigation.current(), Some(Target::Legacy(_))));
    assert_eq!(
        state(|s| s.events.clone()),
        vec!["mutex_create", "mutex_drop"]
    );
    super::super::dialog_tests::drop_app();
}

#[test]
fn sync_wifi_projects_only_the_cancel_bit_after_a_direct_push() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    for connected in [false, true] {
        let app = kb::wifi_app();
        kb::wifi_parent(app);
        push_sync_wifi();
        assert!(app.navigation.drain(app));
        let Some(Target::Wifi(target)) = app.navigation.current() else {
            panic!("missing sync Wi-Fi child")
        };
        unsafe { target.as_ref() }.host().prepare_result(connected);
        app.with_result(Target::Wifi(target), |value| {
            use super::super::{dialog::Result, ActivityResult};
            assert!(matches!(
                (connected, value),
                (false, ActivityResult::Dialog(Some(Result::Cancelled)))
                    | (true, ActivityResult::Dialog(Some(Result::MessageDismissed)))
            ));
        });
        super::super::dialog_tests::drop_app();
        assert_eq!(state(|s| s.events.last().copied()), Some("mutex_drop"));
    }
}

#[test]
fn native_host_keeps_three_pointer_sized_words() {
    assert_eq!(
        core::mem::size_of::<NativeHost>(),
        3 * core::mem::size_of::<usize>()
    );
}
struct Parent {
    connected: bool,
}
impl super::super::Session for Parent {
    fn facts(&self) -> abi::LegacyFacts {
        abi::LegacyFacts {
            kind: abi::SETTINGS,
            reader: 0,
            remote_input: 0,
            prevent_sleep: 0,
            exclusive_storage: 0,
            skip_delay: 0,
            input_over_page: 0,
        }
    }
    fn enter(&self, _: &App) {}
    fn exit(&self) {}
    fn input(&self, _: &App, _: Input) {
        unreachable!()
    }
    fn render(&self, _: &mut abi::RenderToken) -> bool {
        unreachable!()
    }
    fn take_result(&self) -> super::super::ActivityResult {
        unreachable!()
    }
    fn failed_push(&self) {
        unreachable!()
    }
    fn returned(&self, _: &App, result: super::super::ActivityResult) {
        use super::super::{dialog::Result, ActivityResult};
        assert!(!kb::wifi_locked());
        assert_eq!(state(|s| s.events.last().copied()), Some("mutex_drop"));
        assert!(matches!(
            (self.connected, result),
            (false, ActivityResult::Dialog(Some(Result::Cancelled)))
                | (true, ActivityResult::Dialog(Some(Result::MessageDismissed)))
        ));
        event("returned");
    }
}

fn settings_parent(app: &App, connected: bool) {
    let parent = unsafe { Owner::session(|p: *mut Parent| p.write(Parent { connected })) }.unwrap();
    app.navigation.replace(parent, app);
}
fn install(app: &'static App) -> NonNull<Wifi> {
    let owner = settings_child().unwrap();
    let Owner::Wifi(wifi) = &owner else {
        panic!("missing Settings picker");
    };
    let p = wifi.pointer();
    app.navigation.queue(Transition::Push(owner));
    assert!(app.navigation.drain(app));
    p
}
fn tick(app: &App, input: Input) {
    state(|s| s.input = input);
    app.activity_loop();
}
#[test]
fn real_owned_keyboard_returns_after_destroy_publish_unlock_then_wifi_connects_and_saves() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    settings_parent(app, true);
    let target = install(app);
    assert_eq!(facts(target).prevent_sleep, 1);
    state(|s| s.scan = 0);
    tick(app, Input::default());
    kb::wifi_paint(app);
    kb::wifi_text(b"manual-hidden");
    tick(
        app,
        Input {
            released: xp_ui::model::CONFIRM,
            ..Input::default()
        },
    );
    assert!(matches!(
        app.navigation.current(),
        Some(Target::Keyboard(_))
    ));
    kb::wifi_paint(app);
    kb::wifi_key(
        app,
        Input {
            pressed: xp_ui::model::CONFIRM,
            released: xp_ui::model::CONFIRM,
            ..Input::default()
        },
    );
    assert!(matches!(app.navigation.current(),Some(Target::Wifi(p))if p==target));
    kb::wifi_text(b"correct-pass");
    tick(app, Input::default());
    assert!(matches!(
        app.navigation.current(),
        Some(Target::Keyboard(_))
    ));
    kb::wifi_paint(app);
    kb::wifi_key(
        app,
        Input {
            pressed: xp_ui::model::CONFIRM,
            released: xp_ui::model::CONFIRM,
            ..Input::default()
        },
    );
    assert_eq!(state(|s| s.received), 2);
    tick(app, Input::default());
    assert_eq!(
        state(|s| s.connects.clone()),
        vec![(b"manual-hidden".to_vec(), b"correct-pass".to_vec())]
    );
    let descriptors = kb::wifi_descriptor();
    assert_eq!(
        descriptors
            .iter()
            .map(|(_, max, kind)| (*max, *kind))
            .collect::<Vec<_>>(),
        vec![(32, 0), (64, 0)]
    );
    assert_eq!(
        descriptors[0].0,
        unsafe { CStr::from_ptr(i18n::get(0, ids::STR_ENTER_WIFI_SSID)) }.to_bytes()
    );
    state(|s| s.connection = 3);
    tick(app, Input::default());
    kb::wifi_paint(app);
    tick(
        app,
        Input {
            pressed: xp_ui::model::CONFIRM,
            ..Input::default()
        },
    );
    assert!(matches!(app.navigation.current(), Some(Target::Session(_))));
    let events = state(|s| s.events.clone());
    assert!(events.contains(&"save"));
    assert_eq!(events.last(), Some(&"returned"));
    super::super::dialog_tests::drop_app();
}
#[test]
fn settings_allocation_failure_keeps_parent_and_keyboard_failure_cancels_safely() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    settings_parent(app, false);
    state(|s| s.fail_mutex = true);
    assert!(settings_child().is_none());
    state(|s| s.fail_owner = true);
    assert!(settings_child().is_none());
    assert!(matches!(app.navigation.current(), Some(Target::Session(_))));
    assert_eq!(
        state(|s| s.events.clone()),
        vec!["mutex_create", "mutex_create", "mutex_drop"]
    );
    let target = install(app);
    state(|s| s.scan = 0);
    tick(app, Input::default());
    kb::wifi_paint(app);
    for shell in [false, true] {
        kb::wifi_fail_keyboard(shell);
        tick(
            app,
            Input {
                released: xp_ui::model::CONFIRM,
                ..Input::default()
            },
        );
        assert!(matches!(app.navigation.current(),Some(Target::Wifi(p))if p==target));
        kb::wifi_paint(app);
    }
    tick(
        app,
        Input {
            pressed: xp_ui::model::BACK,
            ..Input::default()
        },
    );
    assert!(matches!(app.navigation.current(), Some(Target::Session(_))));
    assert_eq!(state(|s| s.events.last().copied()), Some("returned"));
    super::super::dialog_tests::drop_app();
}
#[test]
fn long_touch_is_classified_before_raw_snapshot_and_uses_the_recorded_point() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    let host = NativeHost::new(Child::Settings).unwrap();
    state(|s| {
        s.input = Input {
            touch_flags: xp_ui::model::TOUCH_HELD,
            ..Input::default()
        };
        s.long = Some((123, 234));
    });
    let (input, long) = host.sample_input(true);
    assert!(long);
    assert_eq!(input.touch_flags, TOUCH_RELEASED);
    assert_eq!((input.touch_x, input.touch_y), (123, 234));
    assert_eq!(
        state(|s| s.events.clone()),
        vec!["mutex_create", "long", "input"]
    );
    drop(host);
    super::super::dialog_tests::drop_app();
    unsafe {
        assert!((*APP.0.get()).is_none());
    }
}

#[test]
#[ignore = "strict-Miri negative control: destroyed App Wi-Fi target"]
fn negative_destroyed_app_wifi_target() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let app = kb::wifi_app();
    kb::wifi_parent(app);
    let target = install(app);
    app.navigation.queue(Transition::Pop);
    app.navigation.drain(app);
    unsafe { target.as_ref() }.host().facts();
}
#[test]
fn restart_and_popup_handoff_follow_the_completed_result() {
    let _serial = super::super::dialog_tests::APP_LOCK.lock().unwrap();
    let _app = kb::wifi_app();
    for (child, cancel, connect) in [
        (Child::Settings, true, true),
        (Child::Sync, true, false),
        (Child::Calibre, true, false),
        (Child::Reader, false, true),
        (Child::Transfer, false, false),
        (Child::Auth, false, false),
    ] {
        let owner = direct_child(child).unwrap();
        let Owner::Wifi(wifi) = &owner else {
            unreachable!()
        };
        let target = wifi.pointer();
        let host = unsafe { target.as_ref() }.host();
        assert_eq!(host.allow_auto(), child != Child::Settings);
        if child == Child::Settings {
            assert!(!host.handoff());
        }
        for connected in [false, true] {
            host.prepare_result(connected);
            assert_eq!(host.handoff(), if connected { connect } else { cancel });
            let cancelled = match result_source(target) {
                ResultSource::Reader { cancelled } => {
                    assert!(child == Child::Reader);
                    cancelled
                }
                ResultSource::Sync { cancelled } => {
                    assert!(child != Child::Reader);
                    cancelled
                }
            };
            assert_ne!(cancelled, connected);
        }
    }
    super::super::dialog_tests::drop_app();
}

impl wifi_owner::Credentials for NativeHost {
    fn lookup(
        _: Option<&[u8]>,
    ) -> Result<Option<wifi_owner::Credential>, xp_ui::network::wifi_resources::Error> {
        Ok(None)
    }
    fn load() {
        assert!(kb::wifi_locked());
        event("store_load");
    }
    fn count() -> u32 {
        0
    }
    fn has(_: &[u8]) -> bool {
        false
    }
    fn save(_: &[u8], _: &[u8]) {
        assert!(kb::wifi_locked() && state(|s| s.resource));
        event("save");
    }
    fn remove(_: &[u8]) {}
    fn last(_: &[u8]) {
        assert!(kb::wifi_locked() && !state(|s| s.resource));
        event("last");
    }
}
