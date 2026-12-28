// SAFETY(unsafe_code): This host fixture lends aligned list records under a single simulated render lock.
// The static operations tables below use the same operand type at capture, visit and destruction.
use super::*;
use crate::app::scene::{
    kept::{self, Head},
    list::{memo, Replay, Use},
    shown_list,
};

#[repr(C)]
struct Record {
    owner: Raw,
    replay: Replay,
    memo: memo::Memo,
}
const COMMANDS: &[Command] = &[CLEAR];
const _: () = assert!(size_of::<Record>() <= size_of::<[Command; 8]>());

#[no_mangle]
unsafe extern "C" fn picture_start() {
    assert_eq!(LIVE.get(), 0);
    COUNTING.set(true);
}

#[no_mangle]
unsafe extern "C" fn picture_end() {
    COUNTING.set(false);
    assert_eq!(LIVE.get(), 0, "a Rust owner still has storage");
    assert!(world(|w| w.source.is_null()));
}

extern "C" {
    fn picture_prepared();
}

#[no_mangle]
unsafe extern "C" fn picture_show(raw: Raw, refuse: bool, complete: bool) -> bool {
    world(|w| w.refuse_source = refuse);
    let installed = frame::prepare(
        &APP,
        &scene(COMMANDS),
        &SHARED.0,
        PLAIN,
        Window::Popups,
        ptr::null_mut(),
    );
    world(|w| w.refuse_source = false);
    let Ok(installed) = installed else {
        return false;
    };
    picture_prepared();
    if complete {
        refresh("list");
    }
    let slot = raw.cast::<Record>();
    slot.write(Record {
        owner: raw,
        replay: rows,
        memo: memo::Memo::default(),
    });
    memo::Memo::finish(ptr::addr_of_mut!((*slot).memo), installed, raw, "list");
    true
}

#[no_mangle]
unsafe extern "C" fn picture_withdraw(raw: Raw) {
    shown_list::withdraw(raw.cast::<[Command; 8]>());
}

unsafe extern "C" fn rows(raw: Raw, visit: Use, context: Raw, out: Raw, repeat: bool) -> bool {
    let memo = &mut (*raw.cast::<Record>()).memo;
    if repeat {
        return sleep_copy::capture(
            &APP,
            &COPY,
            &memo.receipt,
            ptr::null_mut(),
            First::Later,
            out,
            || Some((Commands::copy(COMMANDS, None)?, PLAIN)),
        );
    }
    frame::replay(
        &APP,
        &scene(COMMANDS),
        &SHARED.0,
        PLAIN,
        memo.published(raw),
        visit,
        context,
        out,
    )
    .is_ok()
}

#[no_mangle]
unsafe extern "C" fn picture_keep(raw: Raw) {
    static OPS: kept::Operations = kept::Operations {
        rows: kept_rows,
        destroy,
    };
    memo::keep(&(*raw.cast::<Record>()).memo, &OPS, || ());
}

unsafe extern "C" fn kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    memo::lend(head, visit, context, out, rebuild)
}

unsafe fn rebuild(list: &memo::Kept<()>, out: Raw) -> bool {
    let memo = &list.memo;
    frame::reproduce(
        &APP,
        &scene(COMMANDS),
        &SHARED.0,
        PLAIN,
        &memo.receipt,
        memo.signature,
    )
    .and_then(|again| again.give(&memo.receipt, false, out))
    .is_ok()
}

unsafe extern "C" fn destroy(head: *mut Head) {
    kept::destroy::<memo::Kept<()>>(head)
}

#[no_mangle]
unsafe extern "C" fn picture_stale() {
    world(|w| w.moves = true);
    let result = frame::prepare(
        &APP,
        &scene(COMMANDS),
        &SHARED.0,
        PLAIN,
        Window::Popups,
        ptr::null_mut(),
    );
    world(|w| w.moves = false);
    assert!(matches!(result, Err(Refusal::Stale)));
}

#[no_mangle]
unsafe extern "C" fn picture_options(raw: Raw) -> bool {
    (*raw.cast::<Record>()).memo.receipt.has_options()
}

#[no_mangle]
unsafe extern "C" fn picture_choice(raw: Raw, selection: i32) -> bool {
    struct Choice {
        popup: Popup,
        drawn: bool,
    }
    unsafe extern "C" fn choose(context: Raw, rows: *mut Rows) {
        let choice = &mut *context.cast::<Choice>();
        choice.drawn = ((*rows).popup.unwrap())((*rows).owner, ptr::from_ref(&choice.popup).cast());
    }
    let mut choice = Choice {
        popup: Popup {
            options: (&raw const WIDGET).cast(),
            progress: selection,
            ..NONE
        },
        drawn: false,
    };
    rows(
        raw,
        Some(choose),
        ptr::from_mut(&mut choice).cast(),
        ptr::null_mut(),
        false,
    ) && choice.drawn
}
