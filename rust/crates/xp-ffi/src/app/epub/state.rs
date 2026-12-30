#![forbid(unsafe_code)]
extern crate alloc;

pub(super) use xp_ui::reader::SessionAccounting;

#[derive(Clone, Copy, Default)]
pub(super) struct Position {
    pub(super) spine: i32,
    pub(super) page: i32,
}
#[derive(Clone, Copy, Default)]
pub(super) struct CachedPosition {
    pub(super) spine: i32,
    pub(super) pages: i32,
    pub(super) offset: Option<u32>,
}
#[derive(Clone, Copy, Default)]
pub(super) struct DeferredPosition {
    pub(super) page: Option<u16>,
    pub(super) offset: Option<u32>,
    pub(super) percent: bool,
    pub(super) spine_progress: f32,
}
#[derive(Clone, Copy, Default)]
pub(super) struct History {
    pub(super) positions: [Position; 3],
    pub(super) depth: u8,
}
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Overlay {
    #[default]
    Page,
    Toolbar,
    Contents,
    Text,
    More,
}
#[derive(Clone, Copy, Default)]
pub(super) enum LoadFailure {
    #[default]
    None,
    Protected,
    Memory,
    Expired,
    Unverified,
    #[cfg(all(feature = "display-uc8253", crust_shipping, not(feature = "app-test")))]
    IndexMemory,
}
#[derive(Clone, Copy)]
pub(super) enum Notice {
    BookmarkAdded,
    BookmarkRemoved,
    Dictionary,
    FontDamaged,
    ClipSaved,
    ClipRemoved,
    ClipLimit,
    ClipFailed,
    ClipDeleteFailed,
    ClipExportFailed,
}
#[derive(Clone, Copy)]
pub(super) struct TimedNotice {
    pub(super) message: Notice,
    pub(super) since: u32,
}
#[derive(Clone, Copy, Default)]
pub(super) struct BasePublication {
    pub(super) session: SessionAccounting,
    pub(super) refresh_counter: i32,
    pub(super) refresh_requests: u8,
    pub(super) end_ready: bool,
    pub(super) rendered: bool,
    pub(super) remembered: bool,
}
#[cfg(all(
    feature = "display-uc8253",
    crust_shipping,
    not(feature = "simple-band-compare")
))]
pub(super) type MenuBackground = Option<alloc::boxed::Box<super::children::menu_underlay::Visit>>;
#[cfg(not(all(
    feature = "display-uc8253",
    crust_shipping,
    not(feature = "simple-band-compare")
)))]
pub(super) type MenuBackground = ();

#[derive(Default)]
pub(super) enum ChildIntent {
    #[default]
    None,
    Menu(MenuBackground),
    Chapter,
    Percent(MenuBackground),
    TextSettings {
        from_overlay: bool,
    },
    Footnote {
        reopen_menu: bool,
    },
    Selection(super::child::SelectionCapture),
    Dictionary(Option<[u16; 2]>),
    Bookmarks,
    Clippings,
    Qr,
    Wifi,
}
#[derive(Clone, Copy, Default)]
pub(super) enum PopupIntent {
    #[default]
    None,
    FontSize,
    Spacing,
    Alignment,
    Orientation,
    AutoTurn,
    LoadFailure {
        offer_sync: bool,
    },
    RetryTime,
}
#[derive(Clone, Copy, Default)]
pub(super) struct SectionFacts {
    pub(super) pages: u16,
    pub(super) estimated_pages: i32,
    pub(super) building: bool,
    #[cfg(feature = "app-test")]
    pub(super) complete: bool,
    pub(super) partial: bool,
}
#[derive(Clone, Copy, Default)]
pub(super) struct ResourceFacts {
    pub(super) book: bool,
    pub(super) section: Option<SectionFacts>,
    pub(super) spine_count: i32,
    pub(super) frame_stale: bool,
    pub(super) radio_released: bool,
}
#[derive(Clone, Copy, Default)]
pub(super) struct SceneGate {
    pub(super) suppress_buttons: u16,
    pub(super) failed: bool,
    pub(super) suppress_contact: bool,
}

#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    not(feature = "app-test")
))]
#[derive(Default)]
pub(super) struct PageRecovery {
    pub(super) committed_position: Option<Position>,
    pub(super) committed_clips: Option<(u16, u32)>,
    pub(super) committed_range: Option<super::section_owner::PageRange>,
    pub(super) retry_position: Option<Position>,
    pub(super) retry_gesture: bool,
    pub(super) before_indexing: Option<super::render_resources::ActionLabels>,
}

// Shared scalar state only. Readers copy the required fields, never a whole State.
#[derive(Default)]
pub(super) struct State {
    pub(super) ready: bool,
    pub(super) accepts_remote_input: bool,
    pub(super) base: BasePublication,
    pub(super) current: Position,
    pub(super) next_page: i32,
    pub(super) cached: CachedPosition,
    pub(super) visible_offset: Option<u32>,
    pub(super) deferred: DeferredPosition,
    pub(super) history: History,
    pub(super) last_saved: (i32, i32, i32),
    pub(super) fallback_spine: i32,
    pub(super) idle_prewarm: Position,
    pub(super) idle_offset: u8,
    pub(super) idle_backward: bool,
    pub(super) last_turn_ms: u32,
    pub(super) turn_duration_ms: u32,
    pub(super) last_render_ms: u32,
    #[cfg(all(feature = "display-uc8253", not(feature = "reader-strips")))]
    pub(super) retry_render: bool,
    pub(super) manual_turn: i8,
    pub(super) manual_touch: bool,
    pub(super) auto_turn: bool,
    pub(super) screenshot: bool,
    pub(super) sync_save_error: bool,
    pub(super) page_retries: u8,
    pub(super) bookmark_notice: Option<TimedNotice>,
    pub(super) dictionary_notice: Option<TimedNotice>,
    pub(super) font_notice: Option<TimedNotice>,
    pub(super) clipping_notice: Option<TimedNotice>,
    pub(super) bookmarked: bool,
    pub(super) bookmark_removed: bool,
    pub(super) recents_removed: bool,
    pub(super) move_to_read: bool,
    pub(super) overlay: Overlay,
    pub(super) focused_tool: i32,
    pub(super) panel_index: i32,
    pub(super) panel_hold_jumped: bool,
    pub(super) panel_cursor: bool,
    // Published with the panel mode; render never queries live input for layout.
    pub(super) panel_dense: bool,
    pub(super) page_stored: bool,
    #[cfg(all(
        feature = "display-uc8253",
        not(feature = "reader-strips"),
        crust_shipping,
        not(feature = "app-test")
    ))]
    pub(super) toolbar_retry: super::toolbar_bands::Pending,
    pub(super) refresh_pending: bool,
    pub(super) auto_option: u8,
    pub(super) last_percent: u8,
    pub(super) link_note_drawn: Option<u8>,
    pub(super) viewport: (u16, u16),
    pub(super) link_margins: (i32, i32),
    pub(super) partial_start_failed: bool,
    pub(super) heap_paused: bool,
    pub(super) failed_build_spine: i32,
    pub(super) build_popup: bool,
    pub(super) orientation: u8,
    pub(super) failure: LoadFailure,
    pub(super) facts: ResourceFacts,
    pub(super) child: ChildIntent,
    pub(super) selected_menu_action: Option<xp_ui::reader::menu_parent::Action>,
    pub(super) popup: PopupIntent,
    pub(super) scene_gate: SceneGate,
}

impl State {
    pub(super) fn new(fast_initial: bool, refresh_frequency: i32) -> Self {
        Self {
            base: BasePublication {
                refresh_counter: if fast_initial {
                    refresh_frequency.max(2)
                } else {
                    0
                },
                ..BasePublication::default()
            },
            last_saved: (-1, -1, -1),
            fallback_spine: -1,
            idle_prewarm: Position {
                spine: -1,
                page: -1,
            },
            failed_build_spine: -1,
            ..Self::default()
        }
    }
}

pub(super) struct RenderFrame {
    pub(super) base: BasePublication,
}
