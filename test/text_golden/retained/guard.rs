//! Single-threaded host bindings for the dictionary band owners.
extern crate alloc;
use super::{
    definition_owned::DefinitionOwner, definition_physical::PayloadStorage,
    selection_owned::Lookup, selection_physical::LookupStorage, Physical,
};
use crate::app::{
    abi::{self as app_abi, Text},
    epub::{
        abi::{XpEpubLeaves, XpEpubSettings},
        page_owner::Page,
        render_resources::{
            physical::{Kind, Op, Query},
            FontScan,
        },
    },
    test_resources,
};
use crate::display_source::DisplaySource;
use alloc::boxed::Box;
use core::ffi::c_void;
use xp_ui::{
    dictionary::{definition, popup},
    reader_chrome::list,
    scene::{Command, Rect},
};

#[path = "toolbar_owner/test_leaves.rs"]
mod test_leaves;

pub(super) struct Bindings {
    pub resources: &'static app_abi::Resources,
    pub epub: &'static XpEpubLeaves,
    runtime: &'static app_abi::Runtime,
    font: i32,
    popup: i32,
}
static mut SESSION: Option<Bindings> = None;

pub(super) unsafe fn bindings() -> Option<&'static Bindings> {
    (&*core::ptr::addr_of!(SESSION)).as_ref()
}

extern "C" {
    fn guard_alloc(domain: u8, bytes: usize) -> *mut u8;
    fn guard_free(domain: u8, ptr: *mut u8);
    fn guard_translate(id: u16) -> Text;
    fn guard_draw(command: *const Command, clip: Rect, text: Text);
    fn guard_width(text: Text, font: i32, style: u8) -> i32;
    fn guard_height(font: i32) -> i32;
    fn guard_footer(labels: *const app_abi::TerminatedText);
    fn guard_source(source: *mut DisplaySource) -> u8;
    fn guard_refresh(mode: u8);
    fn guard_strip(buffer: *mut u8, y: u16, rows: u16);
    fn guard_lookup(storage: *mut LookupStorage, query: Text);
    fn guard_result(
        storage: *mut PayloadStorage,
        lookup: *mut LookupStorage,
        sink: app_abi::TextSink,
        context: *mut c_void,
        html: *mut u8,
    ) -> u8;
    fn guard_log(level: u8, tag: Text, message: Text);
    fn guard_detach();
}

const SCREEN: Rect = Rect {
    x: 0,
    y: 0,
    w: 528,
    h: 792,
};

unsafe extern "C" fn lock() {}
unsafe extern "C" fn settings(_: u8, out: *mut XpEpubSettings) {
    out.write(core::mem::zeroed());
    (*out).font = bindings().unwrap().font;
}
unsafe extern "C" fn query(q: u8) -> u32 {
    if q == Query::Inverted as u8 {
        return 0;
    }
    assert!(q == Query::UsesBandPath as u8 || q == Query::IsBw as u8);
    1
}
unsafe extern "C" fn operation(op: *const Op) -> u32 {
    let op = &*op;
    assert!(op.kind == Kind::StripBegin as u8 || op.kind == Kind::StripEnd as u8);
    guard_strip(op.buffer, op.y, op.rows);
    1
}
unsafe extern "C" fn popup_layout(out: *mut popup::Layout) {
    out.write(popup::Layout {
        screen: SCREEN,
        top_ratio: 0.5,
        margin_x: 12,
        margin_y: 8,
        frame: 2,
        radius: 3,
        font: bindings().unwrap().popup,
        ..Default::default()
    });
}
unsafe extern "C" fn definition_layout(out: *mut definition::Layout, _: i32, _: i32) -> u8 {
    out.write(definition::Layout {
        screen: SCREEN,
        header_height: 80,
        hints_height: 44,
        side_padding: 10,
        spacing: 4,
        ..Default::default()
    });
    1
}
unsafe extern "C" fn orientation(value: u8) {
    assert_eq!(value, 0);
}
unsafe extern "C" fn drop_lookup(_: *mut LookupStorage) {}
unsafe extern "C" fn drop_payload(_: *mut PayloadStorage) {}

#[no_mangle]
unsafe extern "C" fn guard_init(owner: app_abi::FontOwner, font: i32, popup: i32) {
    assert!(bindings().is_none());
    let mut leaves = test_leaves::leaves();
    unsafe extern "C" fn begin(scan: *mut FontScan) -> u8 {
        let owner = bindings().unwrap().resources.font_owner.get().cast();
        scan.write(FontScan {
            owner,
            active: true,
        });
        crate::font_runtime::begin(owner.cast());
        1
    }
    unsafe extern "C" fn finish(scan: *mut FontScan) {
        crate::font_runtime::finish((*scan).owner.cast());
    }
    unsafe extern "C" fn end(scan: *mut FontScan) {
        if (*scan).active {
            crate::font_runtime::end((*scan).owner.cast());
        }
    }
    leaves.fonts_prewarm_begin = begin;
    leaves.fonts_prewarm_finish_scan = finish;
    leaves.fonts_prewarm_drop = end;
    leaves.settings_snapshot = settings;
    leaves.render_physical_query = query;
    leaves.render_physical_operation = operation;
    leaves.display_source = guard_source;
    leaves.render_orientation = orientation;
    leaves.log = guard_log;
    let physical = &mut leaves.child_selection_physical;
    physical.lookup_init = guard_lookup;
    physical.lookup_drop = drop_lookup;
    physical.dictionary_popup_layout = popup_layout;
    physical.definition.payload_lookup = guard_result;
    physical.definition.payload_drop = drop_payload;
    physical.definition.layout = definition_layout;
    let resources = app_abi::Resources {
        font_owner: owner,
        buffer_allocate: guard_alloc,
        buffer_release: guard_free,
        text_width: guard_width,
        line_height: guard_height,
        text_draw: guard_draw,
        translate: guard_translate,
        footer_draw: guard_footer,
        refresh: guard_refresh,
        ..test_resources::resources()
    };
    let runtime = app_abi::Runtime {
        model_lock: lock,
        model_unlock: lock,
        ..test_resources::runtime()
    };
    SESSION = Some(Bindings {
        resources: Box::leak(Box::new(resources)),
        epub: Box::leak(Box::new(leaves)),
        runtime: Box::leak(Box::new(runtime)),
        font,
        popup,
    });
}

#[no_mangle]
unsafe extern "C" fn guard_present(wire: Text, word: Text, result: bool) {
    let b = bindings().unwrap();
    let page = Page::from_bytes(b.resources, b.epub, wire.bytes().unwrap(), 0).unwrap();
    let physical = &b.epub.child_selection_physical;
    let lookup = Lookup::try_new(b.runtime, page, [10, 90], b.font, physical, word).unwrap();
    if result {
        let definition =
            DefinitionOwner::try_lookup(b.runtime, &physical.definition, lookup.native.get())
                .unwrap();
        assert_eq!(definition.render_bands(b.resources, b.epub), Some(true));
        guard_detach();
    } else {
        // The selector borrows the previously rendered page and its resident mini.
        let page = (&*lookup.page.get()).as_ref().unwrap();
        let owner = b.resources.font_owner.get().cast();
        crate::font_runtime::begin(owner);
        assert_eq!(
            crate::page_render::direct::paint_current(page.arena(), b.font, 10, 90, 0),
            0
        );
        crate::font_runtime::finish(owner);
        crate::font_runtime::end(owner);
        lookup.render(b.resources, b.epub, SCREEN).unwrap();
        guard_detach();
    }
}
