extern crate std;
use super::*;
use core::mem::{size_of, MaybeUninit};

#[test]
fn in_place_fields_are_valid_before_the_first_borrow() {
    let mut frame = MaybeUninit::<Frame<super::super::wifi_resources::Global>>::uninit();
    unsafe { Frame::initialize(frame.as_mut_ptr()) };
    let mut frame = unsafe { frame.assume_init() };
    assert!(frame.commands.as_slice().is_empty());
    assert!(frame.rows.as_slice().is_empty());
    assert!(frame.text.as_bytes().is_empty());
    frame.text.try_assign(b"prepared").unwrap();
    assert_eq!(frame.text.as_bytes(), b"prepared");
    assert_eq!(frame.state.count, 0);
    assert_eq!(frame.needs_capacity, 0);
    assert!(size_of::<Frame<super::super::wifi_resources::Global>>() > 256);
}
use super::test_host::*;
use core::ffi::CStr;
use std::{vec, vec::Vec};

#[test]
fn layout_uses_live_touch_metrics_and_keeps_padding_for_missing_fonts() {
    let (owner, f) = rig();
    let base = owner.layout().0.base;
    assert_eq!((base.list.row_height, base.preview_height), (40, 48));
    let mut facts = f.layout.get();
    facts.base.touch = 1;
    facts.base.list.font = -1;
    f.layout.set(facts);
    let base = owner.layout().0.base;
    assert_eq!((base.list.row_height, base.preview_height), (0, 8));
}

#[test]
fn empty_label_is_a_valid_zero_width() {
    use crate::settings::view::Resources;
    let (owner, _fixture) = rig();
    let mut view = view::View { owner: &owner };
    assert_eq!(view.width(wifi_view::ERROR, 0, 0), Ok(0));
}

fn phase(owner: &Wifi<TestHost>) -> u8 {
    owner.model(|m| m.state.phase)
}
fn names(owner: &Wifi<TestHost>) -> Vec<Vec<u8>> {
    let _guard = owner.resource();
    unsafe { (*owner.owned()).rows.as_slice() }
        .iter()
        .map(|r| r.ssid().to_vec())
        .collect()
}
#[test]
fn credential_snapshot_survives_store_mutation_and_handle_move() {
    let (owner, f) = rig();
    {
        let mut data = f.data.borrow_mut();
        data.last = b"1".to_vec();
        data.credentials.push((b"1".to_vec(), b"pw".to_vec()));
    }
    {
        let mut call = effects::Call::new(&owner, 0, None);
        assert_eq!(
            wifi::EffectHost::call(&mut call, wifi::Call::LastCredential, 0),
            1
        );
        f.data.borrow_mut().credentials.clear();
        let mut moved = core::convert::identity(call);
        assert_eq!(
            wifi::EffectHost::call(&mut moved, wifi::Call::CredentialFlags, 0),
            2
        );
    }
    assert!(!f.credential.get());
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn saved_load_hidden_connect_failure_and_forget_release_snapshot() {
    let (owner, f) = rig();
    f.auto.set(true);
    f.data
        .borrow_mut()
        .credentials
        .push((b"1".to_vec(), b"pw".to_vec()));
    owner.enter();
    assert_eq!(phase(&owner), Phase::Scanning as u8);
    assert!(!f.credential.get());
    scanned(&owner, &f, vec![]);
    assert!(owner.render());
    key(&f, 0, model::CONFIRM);
    owner.poll();
    owner.keyboard_returned(Some(b"1"));
    key(&f, 0, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Connecting as u8);
    assert!(!f.credential.get());
    f.data.borrow_mut().connection = 1;
    owner.poll();
    assert_eq!(phase(&owner), Phase::Failed as u8);
    assert!(owner.render());
    key(&f, model::BACK, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Forget as u8);
    assert!(owner.render());
    key(&f, model::RIGHT, 0);
    owner.poll();
    key(&f, model::CONFIRM, 0);
    owner.poll();
    assert!(f.data.borrow().credentials.is_empty());
    assert!(!f.credential.get());
    owner.exit();
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn scan_dedup_ranking_ties_and_hidden_last_survive_a_stable_owner_move() {
    let (owner, f) = rig();
    f.data
        .borrow_mut()
        .credentials
        .push((b"saved".to_vec(), b"pw".to_vec()));
    owner.enter();
    assert_eq!(phase(&owner), Phase::Scanning as u8);
    scanned(
        &owner,
        &f,
        vec![
            row(b"zeta", -50, true),
            row(b"alpha", -50, false),
            row(b"saved", -90, true),
            row(b"zeta", -30, false),
            row(b"", -1, false),
        ],
    );
    assert_eq!(
        names(&owner),
        vec![
            b"saved".to_vec(),
            b"zeta".to_vec(),
            b"alpha".to_vec(),
            Vec::new()
        ]
    );
    assert_eq!(owner.model(|m| m.state.real_count), 3);
    let target = owner.pointer();
    let mut retained = Vec::new();
    retained.push(owner);
    let owner = retained.pop().unwrap();
    assert_eq!(owner.pointer(), target);
    assert!(unsafe { target.as_ref() }.render());
    assert!(owner.model(|m| m.ready));
    key(&f, model::BACK, 0);
    owner.poll();
    assert_eq!(f.data.borrow().results, vec![false]);
    let events = f.events.borrow();
    assert!(events.iter().position(|e| *e == "result") < events.iter().position(|e| *e == "pop"));
    drop(events);
    owner.exit();
    drop(owner);
    assert_eq!(live(), 0);
    let events = f.events.borrow();
    assert_eq!(events.last(), Some(&"native_drop"));
    assert_eq!(events[events.len() - 2], "free");
}
#[test]
fn equal_rank_rows_keep_first_scan_order_after_a_stronger_duplicate() {
    let (owner, f) = rig();
    owner.enter();
    scanned(
        &owner,
        &f,
        vec![
            row(b"z", -50, false),
            row(b"a", -20, false),
            row(b"z", -20, true),
            row(b"m", -20, false),
        ],
    );
    assert_eq!(
        names(&owner),
        vec![b"z".to_vec(), b"a".to_vec(), b"m".to_vec(), Vec::new()]
    );
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn every_scan_construction_allocation_failure_keeps_sdk_results_for_retry() {
    for failure in 0..6 {
        let (owner, f) = rig();
        owner.enter();
        f.events.borrow_mut().clear();
        f.data.borrow_mut().scan = vec![
            row(b"long-network-one-1234", -40, false),
            row(b"long-network-two-5678", -50, true),
        ];
        f.data.borrow_mut().scan_complete = 2;
        fail_after(failure);
        owner.poll();
        assert_eq!(phase(&owner), Phase::Scanning as u8, "failure {failure}");
        assert!(
            !f.events.borrow().contains(&"scan_delete"),
            "failure {failure} deleted the scan"
        );
        assert!(owner.model(|m| m.gate.failed()));
        owner.poll();
        assert_eq!(phase(&owner), Phase::List as u8);
        assert_eq!(names(&owner).len(), 3);
        assert!(owner.render());
        drop(owner);
        assert_eq!(live(), 0, "failure {failure}");
    }
}
#[test]
fn saved_auto_credentials_drop_before_connect_and_back_disconnects_before_result() {
    let (owner, f) = rig();
    f.auto.set(true);
    f.data.borrow_mut().credentials.push((
        b"long-saved-network-name".to_vec(),
        b"long-saved-password-value".to_vec(),
    ));
    f.data.borrow_mut().last = b"long-saved-network-name".to_vec();
    owner.enter();
    assert_eq!(phase(&owner), Phase::AutoConnecting as u8);
    assert!(!f.credential.get());
    let events = f.events.borrow();
    assert!(
        events.iter().position(|e| *e == "credential_drop")
            < events.iter().position(|e| *e == "connect")
    );
    drop(events);
    assert!(owner.render());
    key(&f, model::BACK, 0);
    owner.poll();
    assert_eq!(f.data.borrow().results, vec![false]);
    let events = f.events.borrow();
    let result = events.iter().rposition(|e| *e == "result").unwrap();
    assert_eq!(
        events[..result].iter().rev().find(|e| **e == "disconnect"),
        Some(&"disconnect")
    );
    drop(events);
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn password_cancel_repaints_the_populated_list_without_scanning_again() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"protected", -40, true)]);
    assert!(owner.render());
    assert!(owner.presented_commands(1).is_some());
    assert!(owner.presented_commands(u16::MAX).is_none());
    key(&f, 0, model::CONFIRM);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Password as u8);
    f.events.borrow_mut().clear();
    owner.keyboard_returned(None);
    key(&f, 0, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::List as u8);
    assert!(owner.render());
    assert!(!f.events.borrow().contains(&"scan_begin"));
    assert!(f.data.borrow().connects.is_empty());
    drop(owner);
    assert_eq!(live(), 0);
}

#[test]
fn password_result_connect_save_and_connected_effect_order_match_native() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"private", -40, true)]);
    assert!(owner.render());
    key(&f, 0, model::CONFIRM);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Password as u8);
    assert_eq!(f.data.borrow().keyboard, vec![false]);
    owner.keyboard_returned(Some(b"secret"));
    key(&f, 0, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Connecting as u8);
    assert_eq!(
        f.data.borrow().connects,
        vec![(b"private".to_vec(), b"secret".to_vec())]
    );
    f.events.borrow_mut().clear();
    f.data.borrow_mut().connection = 3;
    owner.poll();
    assert_eq!(phase(&owner), Phase::Save as u8);
    let events = f.events.borrow();
    let selected: Vec<_> = events
        .iter()
        .copied()
        .filter(|e| {
            [
                "connected",
                "clock_sync",
                "clock_mark",
                "clock_save",
                "trusted_time",
                "store_last",
                "plugin",
            ]
            .contains(e)
        })
        .collect();
    assert_eq!(
        selected,
        vec![
            "connected",
            "clock_sync",
            "clock_mark",
            "clock_save",
            "trusted_time",
            "store_last",
            "plugin"
        ]
    );
    drop(events);
    assert!(owner.render());
    key(&f, model::CONFIRM, 0);
    owner.poll();
    assert_eq!(f.data.borrow().results, vec![true]);
    let events = f.events.borrow();
    assert!(
        events.iter().position(|e| *e == "store_save") < events.iter().position(|e| *e == "result")
    );
    drop(events);
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn cancelling_forget_keeps_the_selected_row_and_does_not_connect_on_release() {
    let (owner, f) = rig();
    for ssid in [b"a", b"b"] {
        f.data
            .borrow_mut()
            .credentials
            .push((ssid.to_vec(), Vec::new()));
    }
    owner.enter();
    scanned(
        &owner,
        &f,
        vec![row(b"a", -30, false), row(b"b", -50, false)],
    );
    assert!(owner.render());
    key(&f, model::NAV_NEXT, 0);
    owner.poll();
    let rows = names(&owner);
    for cancel in [model::CONFIRM, model::BACK, 0] {
        assert!(owner.render());
        key(&f, model::LEFT, 0);
        owner.poll();
        assert_eq!(phase(&owner), Phase::Forget as u8);
        assert!(owner.render());
        f.events.borrow_mut().clear();
        if cancel == 0 {
            owner.run(
                2,
                2,
                Some(Input {
                    action: 3,
                    value: 0,
                    touch_flags: model::TOUCH_RELEASED,
                    ..Input::default()
                }),
            );
        } else {
            key(&f, cancel, 0);
            owner.poll();
            key(&f, 0, cancel);
            owner.poll();
        }
        assert_eq!(phase(&owner), Phase::List as u8);
        assert_eq!(owner.model(|m| m.state.list.selected), 1);
        assert_eq!(names(&owner), rows);
        assert_eq!(f.data.borrow().credentials.len(), 2);
        let events = f.events.borrow();
        assert!(!events.contains(&"scan_begin"));
        assert_eq!(events.iter().filter(|e| **e == "update").count(), 1);
    }
    key(&f, model::LEFT, 0);
    owner.poll();
    key(&f, model::RIGHT, 0);
    owner.poll();
    key(&f, model::CONFIRM, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Scanning as u8);
    assert_eq!(f.data.borrow().credentials.len(), 1);
}

#[test]
fn forget_preserves_status_until_rebuild_and_uses_render_resource_transaction() {
    let (owner, f) = rig();
    f.data
        .borrow_mut()
        .credentials
        .push((b"saved".to_vec(), b"pw".to_vec()));
    owner.enter();
    scanned(&owner, &f, vec![row(b"saved", -40, true)]);
    assert!(owner.render());
    key(&f, model::LEFT, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Forget as u8);
    let before = {
        let _guard = owner.resource();
        (unsafe { (*owner.owned()).rows.as_slice() })[0].status()
    };
    {
        let mut call = effects::Call::new(
            &owner,
            owner.model(|m| m.state.list.navigation_revision),
            None,
        );
        wifi::EffectHost::call(&mut call, wifi::Call::Forget, 0);
    }
    {
        let _guard = owner.resource();
        let rows = unsafe { (*owner.owned()).rows.as_slice() };
        assert!(!rows[0].saved());
        assert_eq!(rows[0].status(), before);
    }
    assert!(f.data.borrow().credentials.is_empty());
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn keyboard_cancel_empty_hidden_and_copy_failure_leave_a_usable_parent() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![]);
    assert!(owner.render());
    key(&f, 0, model::CONFIRM);
    owner.poll();
    assert_eq!(phase(&owner), Phase::HiddenSsid as u8);
    owner.keyboard_returned(Some(b""));
    assert_eq!(phase(&owner), Phase::List as u8);
    key(&f, 0, model::CONFIRM);
    owner.poll();
    owner.keyboard_returned(None);
    assert_eq!(phase(&owner), Phase::List as u8);
    key(&f, 0, model::CONFIRM);
    owner.poll();
    fail_after(0);
    owner.keyboard_returned(Some(b"new-long-hidden-network-name"));
    assert_eq!(phase(&owner), Phase::List as u8);
    assert!(f.events.borrow().contains(&"snapshot_oom"));
    assert!(owner.render());
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn prepared_render_has_no_new_representation_allocations_and_capacity_demand_uses_loop() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"public", -40, false)]);
    assert!(owner.render());
    let before = live();
    let (painted, allocations) = crate::boot::count_allocations(|| owner.render());
    assert!(painted);
    assert_eq!(allocations, 0);
    assert_eq!(live(), before);
    let mut layout = f.layout.get();
    layout.base.list.row_height = 1;
    layout.base.list.screen.h = 1600;
    layout.base.safe.h = 1600;
    layout.base.list.area.h = 1600;
    f.layout.set(layout);
    // More visible source rows make the new orientation exceed prepared storage.
    {
        let _guard = owner.resource();
        let rows = unsafe { &mut (*owner.owned()).rows };
        rows.clear();
        for i in 0..30 {
            rows.try_push(Row::scan(b"x", -40, false, false, i).unwrap())
                .unwrap();
        }
    }
    owner.model(|m| {
        m.state.count = 30;
        m.state.generation += 1;
    });
    let (rejected, allocations) = crate::boot::count_allocations(|| owner.render());
    assert!(!rejected);
    assert_eq!(allocations, 0);
    assert_eq!(unsafe { (*owner.frame()).needs_capacity }, 1);
    f.data.borrow_mut().scan_complete = -1;
    owner.poll();
    assert_eq!(unsafe { (*owner.frame()).needs_capacity }, 0);
    assert!(owner.render());
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn rejection_before_store_lock_blocks_forget() {
    let (owner, f) = rig();
    f.data
        .borrow_mut()
        .credentials
        .push((b"saved".to_vec(), b"pw".to_vec()));
    owner.enter();
    scanned(&owner, &f, vec![row(b"saved", -40, true)]);
    assert!(owner.render());
    key(&f, model::LEFT, 0);
    owner.poll();
    assert!(owner.render());
    key(&f, model::DOWN, 0);
    owner.poll();
    f.reject_at.set(Some("render_lock"));
    key(&f, model::CONFIRM, 0);
    owner.poll();
    assert!(!f.events.borrow().contains(&"store_remove"));
    assert_eq!(f.data.borrow().credentials.len(), 1);
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn oversized_persisted_ssid_never_becomes_flow_text() {
    for status in [1, 3, 4] {
        let (owner, f) = rig();
        f.auto.set(true);
        {
            let mut data = f.data.borrow_mut();
            data.last = vec![b'w'; 255];
            data.credentials.push((vec![b'w'; 255], b"pw".to_vec()));
        }
        owner.enter();
        assert_eq!(phase(&owner), Phase::AutoConnecting as u8);
        assert!(owner.render());
        f.data.borrow_mut().connection = status;
        owner.poll();
        assert!(!matches!(
            Phase::read(phase(&owner)),
            Some(Phase::Save | Phase::Forget)
        ));
        assert!(owner.render());
        owner.exit();
        drop(owner);
        assert_eq!(live(), 0);
    }
}
#[test]
fn flow_text_loans_fit_every_language_and_headers_are_restored_on_repaint() {
    let (owner, f) = rig();
    owner.enter();
    unsafe { (*owner.owned()).selected.try_assign(&[b'w'; 32]).unwrap() };
    for language in 0..xp_core::i18n::LANGUAGE_COUNT {
        let mut layout = f.layout.get();
        layout.language = language;
        f.layout.set(layout);
        for phase in [Phase::Save, Phase::Forget] {
            owner.model(|m| {
                m.state.phase = phase as u8;
                m.state.count = 0;
            });
            owner.prepare(&owner.model(|m| m.state)).unwrap();
            f.capture.set(true);
            f.labels.borrow_mut().clear();
            f.events.borrow_mut().clear();
            assert!(owner.render());
            let labels = f.labels.borrow().clone();
            assert!(!f.events.borrow().contains(&"allocate"));
            assert_eq!(unsafe { (*owner.frame()).mac[0] }, b'x');
            f.labels.borrow_mut().clear();
            assert!(owner.render());
            assert_eq!(*f.labels.borrow(), labels);
            assert!(!f.events.borrow().contains(&"allocate"));
        }
    }
    owner.exit();
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn all_translations_fit_inline_mac_and_count_buffers_and_render_every_phase() {
    for language in 0..xp_core::i18n::LANGUAGE_COUNT {
        for id in [
            xp_core::i18n::ids::STR_WIFI_NETWORKS,
            xp_core::i18n::ids::STR_NETWORK_LEGEND,
            xp_core::i18n::ids::STR_SCANNING,
            xp_core::i18n::ids::STR_FINDING_SAVED_WIFI,
            xp_core::i18n::ids::STR_CONNECTING,
            xp_core::i18n::ids::STR_CONNECTING_SAVED_WIFI,
        ] {
            let text = unsafe { CStr::from_ptr(xp_core::i18n::get(language, id)) };
            assert!(
                text.to_bytes().len() + 5 <= 80,
                "two terminators and an ellipsis"
            );
        }
        let mut mac = [0; 64];
        let mut count = [0; 64];
        view::mac(&mut mac, language, &[0xff; 6], true);
        view::count(&mut count, language, 32767).unwrap();
        assert!(CStr::from_bytes_until_nul(&mac)
            .unwrap()
            .to_bytes()
            .ends_with(b"ff-ff-ff-ff-ff-ff"));
        assert!(CStr::from_bytes_until_nul(&count)
            .unwrap()
            .to_bytes()
            .windows(5)
            .any(|p| p == b"32767"));
    }
    let (owner, f) = rig();
    owner.enter();
    for phase in 0..=9 {
        owner.model(|m| {
            m.state.phase = phase;
            m.state.count = 0;
        });
        let state = owner.model(|m| m.state);
        owner.prepare(&state).unwrap();
        let painted = owner.render();
        assert_eq!(
            painted,
            !matches!(
                Phase::read(phase),
                Some(Phase::Password | Phase::HiddenSsid)
            ),
            "phase {phase}"
        );
    }
    owner.exit();
    assert!(!owner.render());
    drop(owner);
    assert_eq!(live(), 0);
    drop(f);
}
#[test]
#[ignore = "strict-Miri negative control: target has been destroyed"]
fn negative_destroyed_wifi_target() {
    let (owner, _f) = rig();
    let target = owner.pointer();
    drop(owner);
    unsafe { target.as_ref() }.reject();
}
#[test]
#[ignore = "strict-Miri negative control: overlapping model loan"]
fn negative_overlapping_wifi_model() {
    let (owner, _f) = rig();
    let model = owner.model.get();
    let first = unsafe { &mut *model };
    let second = unsafe { &mut *model };
    second.state.count = 1;
    core::hint::black_box(first.state.count);
}

#[test]
fn credential_copy_oom_retries_entry_or_restarts_a_completed_auto_scan() {
    for failure in 0..6 {
        let (owner, f) = rig();
        f.auto.set(true);
        f.data.borrow_mut().credentials.push((
            b"long-saved-network-name".to_vec(),
            b"long-saved-password-value".to_vec(),
        ));
        f.data.borrow_mut().last = b"long-saved-network-name".to_vec();
        fail_after(failure);
        owner.enter();
        assert!(f.data.borrow().connects.is_empty());
        assert!(!f.credential.get());
        if failure <= 3 {
            key(&f, model::BACK, 0);
            owner.poll();
            assert_eq!(f.data.borrow().results, vec![false]);
            assert!(!f.events.borrow().contains(&"disconnect"));
        } else {
            owner.poll();
            assert_eq!(phase(&owner), Phase::AutoConnecting as u8);
        }
        drop(owner);
        assert_eq!(live(), 0);
    }
    for failure in 5..8 {
        let (owner, f) = rig();
        f.auto.set(true);
        f.data.borrow_mut().credentials.push((
            b"long-saved-network-name".to_vec(),
            b"long-saved-password-value".to_vec(),
        ));
        owner.enter();
        f.events.borrow_mut().clear();
        fail_after(failure);
        scanned(&owner, &f, vec![row(b"long-saved-network-name", -40, true)]);
        assert!(f.events.borrow().contains(&"scan_delete"));
        assert!(f.data.borrow().connects.is_empty());
        owner.poll();
        assert!(f.events.borrow().contains(&"scan_begin"));
        scanned(&owner, &f, vec![row(b"long-saved-network-name", -40, true)]);
        assert_eq!(phase(&owner), Phase::AutoConnecting as u8);
        drop(owner);
        assert_eq!(live(), 0);
    }
}

#[test]
fn cancelled_child_commits_list_even_if_its_repaint_storage_cannot_be_allocated() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![]);
    assert!(owner.render());
    f.keyboard_fail.set(true);
    fail_after(0);
    key(&f, 0, model::CONFIRM);
    owner.poll();
    assert_eq!(phase(&owner), Phase::List as u8);
    assert!(owner.model(|m| m.gate.failed()));
    key(&f, model::BACK, 0);
    owner.poll();
    assert_eq!(f.data.borrow().results, vec![false]);
    drop(owner);
    assert_eq!(live(), 0);
}
#[test]
fn manual_and_hidden_saved_passwords_drop_native_loans_before_connect_and_complete() {
    for hidden in [false, true] {
        let (owner, f) = rig();
        f.data
            .borrow_mut()
            .credentials
            .push((b"saved".to_vec(), b"saved-password".to_vec()));
        owner.enter();
        scanned(
            &owner,
            &f,
            if hidden {
                vec![]
            } else {
                vec![row(b"saved", -40, true)]
            },
        );
        assert!(owner.render());
        key(&f, 0, model::CONFIRM);
        owner.poll();
        if hidden {
            owner.keyboard_returned(Some(b"saved"));
            key(&f, 0, 0);
            owner.poll();
        }
        assert_eq!(phase(&owner), Phase::Connecting as u8);
        assert!(!f.credential.get());
        assert_eq!(
            f.data.borrow().connects,
            vec![(b"saved".to_vec(), b"saved-password".to_vec())]
        );
        f.data.borrow_mut().connection = 3;
        key(&f, 0, 0);
        owner.poll();
        assert_eq!(f.data.borrow().results, vec![true]);
        assert!(!f.events.borrow().contains(&"store_save"));
        drop(owner);
        assert_eq!(live(), 0);
    }
}
#[test]
fn open_connect_and_all_manual_failure_kinds_keep_native_cancel_and_retry_behavior() {
    for status in [1, 4, 0, 3] {
        let (owner, f) = rig();
        owner.enter();
        scanned(&owner, &f, vec![row(b"open", -40, false)]);
        assert!(owner.render());
        key(&f, 0, model::CONFIRM);
        owner.poll();
        assert_eq!(phase(&owner), Phase::Connecting as u8);
        f.data.borrow_mut().connection = status;
        if status == 0 {
            f.now.set(16001);
        }
        key(&f, 0, 0);
        owner.poll();
        if status == 3 {
            assert_eq!(f.data.borrow().results, vec![true]);
        } else {
            assert_eq!(phase(&owner), Phase::Failed as u8);
            let id = match status {
                1 => xp_core::i18n::ids::STR_ERROR_NETWORK_NOT_FOUND,
                4 => xp_core::i18n::ids::STR_ERROR_GENERAL_FAILURE,
                _ => xp_core::i18n::ids::STR_ERROR_CONNECTION_TIMEOUT,
            };
            let _guard = owner.resource();
            assert_eq!(unsafe { CStr::from_ptr((*owner.owned()).error) }, unsafe {
                CStr::from_ptr(xp_core::i18n::get(0, id))
            });
            drop(_guard);
            key(&f, model::CONFIRM, 0);
            owner.poll();
            assert_eq!(phase(&owner), Phase::List as u8);
            assert!(owner.render());
        }
        drop(owner);
        assert_eq!(live(), 0);
    }
}

#[test]
fn phase_generation_and_count_changes_during_paint_never_publish_old_hits() {
    for change in 1..=3 {
        let (owner, f) = rig();
        owner.enter();
        scanned(&owner, &f, vec![row(b"public", -40, false)]);
        assert!(owner.render());
        f.paint_change.set(change);
        assert!(owner.render());
        assert!(!owner.model(|m| m.ready));
        assert!(f.events.borrow().contains(&"update"));
        assert!(f.data.borrow().connects.is_empty());
        drop(owner);
        assert_eq!(live(), 0);
    }
}

#[test]
fn list_paint_keeps_visible_rows_until_source_retirement_and_paint_return() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"visible-network", -40, false)]);
    assert!(owner.render());
    f.capture.set(true);
    f.paint_change.set(4);
    assert!(owner.render());
    assert!(f
        .labels
        .borrow()
        .iter()
        .any(|label| label == b"visible-network"));
    assert!(!owner.model(|m| m.ready));
    let _guard = owner.resource();
    assert!(unsafe { (*owner.frame()).rows.as_slice().is_empty() });
    assert!(!unsafe { (*owner.frame()).painting_rows });
    drop(_guard);
    drop(owner);
    assert_eq!(live(), 0);
}

#[test]
fn failed_paint_recovery_discards_a_held_confirm_release_but_accepts_the_next_gesture() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"private", -40, true)]);
    assert!(owner.render());
    f.input.set((
        Input {
            pressed: model::CONFIRM,
            held: model::CONFIRM,
            ..Input::default()
        },
        false,
    ));
    owner.poll();
    f.paint_ok.set(false);
    assert!(!owner.render());
    f.paint_ok.set(true);
    assert!(owner.render());
    key(&f, 0, model::CONFIRM);
    owner.poll();
    assert_eq!(phase(&owner), Phase::List as u8);
    assert!(f.data.borrow().keyboard.is_empty());
    key(&f, model::CONFIRM, 0);
    owner.poll();
    key(&f, 0, model::CONFIRM);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Password as u8);
    assert_eq!(f.data.borrow().keyboard, vec![false]);
    drop(owner);
    assert_eq!(live(), 0);
}

// INV-WIFI probe: one physical tap, two list moves.
//
// `Sdk` mirrors the button bookkeeping of the pinned SDK InputManager
// (libs/hardware/InputManager/src/InputManager.cpp, freeink-sdk 91af3399):
// `update()` lines 643-685 (5 ms debounce, DEBOUNCE_DELAY in InputManager.h:542),
// `applyStateChange()` lines 472-498 and `getHeldTime()` lines 717-724.
// `snapshot()` follows src/components/RustInputSnapshot.h for the NavNext bit.
// `serial` models the serial-control tap (lib/hal/HalGPIO.cpp:148-157), which
// has no debounce, so its release is visible on the first pass after the hold.
struct Sdk {
    serial: bool,
    current: bool,
    last: bool,
    debounce_at: u32,
    press_start: u32,
    press_finish: u32,
    pressed: bool,
    released: bool,
}
impl Sdk {
    fn new(serial: bool) -> Self {
        Self {
            serial,
            current: false,
            last: false,
            debounce_at: 0,
            press_start: 0,
            press_finish: 0,
            pressed: false,
            released: false,
        }
    }
    fn update(&mut self, now: u32, raw: bool) {
        self.pressed = false;
        self.released = false;
        if raw != self.last {
            self.debounce_at = now;
            self.last = raw;
        }
        if (self.serial || now - self.debounce_at > 5) && raw != self.current {
            self.pressed = raw;
            self.released = !raw;
            if raw {
                self.press_start = now;
            } else {
                self.press_finish = now;
            }
            self.current = raw;
        }
    }
    fn snapshot(&self, now: u32) -> Input {
        let bit = |b: bool| if b { model::NAV_NEXT } else { 0 };
        Input {
            pressed: bit(self.pressed),
            released: bit(self.released),
            held: bit(self.current),
            now_ms: now,
            held_ms: if self.current {
                now - self.press_start
            } else {
                self.press_finish - self.press_start
            },
            ..Input::default()
        }
    }
}

/// Runs the loop task for one physical NavNext tap and returns the rows moved.
/// A paint requested at time t holds the render mutex until t + paint_ms
/// (ActivityManager.cpp:236-250 keeps RenderLock across xp_app_render and the
/// panel refresh). A loop pass whose Wi-Fi poll takes the render lock while the
/// paint runs waits until the paint ends (prepare(), wifi_owner/mod.rs:485-486,
/// called from every publish(), effects.rs:528). Each pass then sleeps 10 ms
/// (driver.rs idle()).
fn tap_moves(tap_ms: u32, paint_ms: u32, serial: bool) -> i32 {
    let (owner, f) = rig();
    owner.enter();
    scanned(
        &owner,
        &f,
        vec![
            row(b"a", -40, true),
            row(b"b", -50, true),
            row(b"c", -60, true),
            row(b"d", -70, true),
        ],
    );
    assert!(owner.render());
    let start = owner.model(|m| m.state.list.selected);
    let mut sdk = Sdk::new(serial);
    let mut now = 10_000;
    let pressed_at = now;
    let mut paint_end = 0;
    while now < pressed_at + tap_ms + paint_ms + 200 {
        f.now.set(now);
        sdk.update(now, now - pressed_at < tap_ms);
        f.input.set((sdk.snapshot(now), false));
        let before = f.events.borrow().len();
        owner.poll();
        let events = f.events.borrow()[before..].to_vec();
        let requested = events.iter().position(|e| *e == "update");
        if paint_end <= now {
            if let Some(at) = requested {
                // The render task starts this paint now.
                paint_end = now + paint_ms;
                let locked_after = events[at..].iter().any(|e| *e == "render_lock");
                if locked_after {
                    now = paint_end;
                }
                assert!(owner.render());
            }
        } else if events.iter().any(|e| *e == "render_lock") {
            now = paint_end;
        }
        now += 10;
    }
    let end = owner.model(|m| m.state.list.selected);
    drop(owner);
    assert_eq!(live(), 0);
    end - start
}

#[test]
fn plain_list_input_does_not_wait_for_the_render_lock_or_read_layout() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"a", -40, true), row(b"b", -50, true)]);
    assert!(owner.render());
    for input in [
        Input {
            pressed: model::NAV_NEXT,
            held: model::NAV_NEXT,
            ..Input::default()
        },
        Input {
            held: model::NAV_NEXT,
            held_ms: 20,
            ..Input::default()
        },
        Input {
            released: model::NAV_NEXT,
            ..Input::default()
        },
        Input::default(),
    ] {
        f.input.set((input, false));
        let before = f.events.borrow().len();
        let reads = f.layout_reads.get();
        owner.poll();
        assert!(
            !f.events.borrow()[before..].contains(&"render_lock"),
            "a plain list pass must not wait for a paint"
        );
        assert_eq!(
            f.layout_reads.get(),
            reads,
            "layout belongs to the render task"
        );
    }
    assert_eq!(owner.model(|m| m.state.list.selected), 1);
    drop(owner);
    assert_eq!(live(), 0);
}

#[test]
fn storage_growth_still_takes_render_before_resource() {
    let (owner, f) = rig();
    owner.enter();
    scanned(&owner, &f, vec![row(b"a", -40, true), row(b"b", -50, true)]);
    assert!(owner.render());
    key(&f, model::RIGHT, 0);
    owner.poll();
    assert_eq!(phase(&owner), Phase::Scanning as u8);
    assert!(owner.render());
    let before = f.events.borrow().len();
    // More rows than the list storage holds: prepare must grow it.
    scanned(
        &owner,
        &f,
        (0..6u8)
            .map(|i| row(&[b'a' + i], -40 - i32::from(i), true))
            .collect(),
    );
    let events = f.events.borrow()[before..].to_vec();
    let render = events.iter().position(|e| *e == "render_lock").unwrap();
    // The test host panics on Resource -> Render; resource follows render here.
    assert_eq!(events[render + 1], "resource_lock");
    assert_eq!(phase(&owner), Phase::List as u8);
    assert!(owner.render());
    drop(owner);
    assert_eq!(live(), 0);
}

#[test]
fn short_tap_during_a_long_paint_moves_one_row() {
    // Before the fix the loop waited for the paint, the SDK debounce kept the
    // released button "held" on the next pass with held_ms counting the paint,
    // and the 500 ms repeat added a second row for any paint over ~490 ms.
    for (tap, paint) in [(80, 600), (30, 600), (150, 520), (200, 490), (80, 1500)] {
        assert_eq!(
            tap_moves(tap, paint, false),
            1,
            "tap {tap} ms, paint {paint} ms"
        );
    }
    assert_eq!(tap_moves(80, 300, false), 1);
    assert_eq!(tap_moves(80, 600, true), 1);
}

#[test]
fn a_real_hold_still_repeats_after_500_ms_and_then_every_500_ms() {
    for paint in [300, 600] {
        assert_eq!(tap_moves(450, paint, false), 1, "paint {paint} ms");
        assert_eq!(tap_moves(550, paint, false), 2, "paint {paint} ms");
        assert_eq!(tap_moves(1000, paint, false), 2, "paint {paint} ms");
        assert_eq!(tap_moves(1100, paint, false), 3, "paint {paint} ms");
        assert_eq!(tap_moves(1600, paint, false), 4, "paint {paint} ms");
    }
}

#[test]
fn saved_rows_rebuild_after_teardown_and_survive_a_failed_rebuild() {
    let (owner, f) = rig();
    owner.enter();
    scanned(
        &owner,
        &f,
        vec![row(b"alpha", -50, false), row(b"zeta", -60, false)],
    );
    let (used, _, _) = owner.build().unwrap();
    assert!(owner.keep_text());
    let text = unsafe { owner.kept_text() };
    let mut commands = unsafe { (*owner.frame()).commands.as_slice()[..used].to_vec() };
    let original = commands.clone();
    let saved = owner.take_saved_view(used).unwrap();
    owner.exit();
    drop(owner);
    let retained = live();
    assert!(retained > 0);
    let rebuild = || Wifi::try_new(TestHost(f.clone())).unwrap();
    fail_after(0);
    assert_eq!(
        rebuild().rebuild_saved_view(&saved, &text, &mut commands),
        None
    );
    assert_eq!(live(), retained);
    commands.fill(Command::default());
    let restored = rebuild();
    assert_eq!(
        restored.rebuild_saved_view(&saved, &text, &mut commands),
        Some(used)
    );
    assert_eq!(commands, original);
    for (id, name) in [(1, c"alpha"), (5, c"zeta")] {
        let command = commands.iter().find(|c| c.resource == id).unwrap();
        let data = restored.labels(command, Some(&text)).unwrap();
        assert_eq!(unsafe { CStr::from_ptr(data.labels[0]) }, name);
    }
    drop(restored);
    assert_eq!(live(), retained);
    drop(saved);
    assert_eq!(live(), 0);
}
