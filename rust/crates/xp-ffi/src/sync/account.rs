// SAFETY(unsafe_code): The SDK constructs its strings and edits options in the startup loan.
// The SDK constructs seven strings in place and seeds defaults at the old
// startup load. The binding lives until their destruction at shutdown. An
// edit can invalidate every borrowed span, never the slots themselves.
#[repr(C)]
pub struct SyncRecord {
    strings: core::mem::MaybeUninit<[[usize; 6]; 7]>,
    pub(crate) options: [u8; 6],
}
pub(crate) static mut ACCOUNT: SyncRecord = SyncRecord {
    strings: core::mem::MaybeUninit::uninit(),
    options: [0; 6],
};

pub(crate) fn options() -> [u8; 6] {
    // SAFETY: The activity task serializes edits with sync work. Copy only
    // scalar options, never take a reference across an edit.
    unsafe { ACCOUNT.options }
}

pub(crate) fn filename() -> bool {
    options()[1] == 0
}

// History treats unknown methods as filename, unlike manual and sleep sync.
pub(crate) fn history_filename() -> bool {
    options()[1] != 1
}

pub(crate) fn on_sleep() -> bool {
    options()[5] != 0
}

pub(crate) fn smart() -> u8 {
    u8::from(options()[4] == 1)
}

pub(crate) fn clippings() -> bool {
    options()[3] != 0
}

pub(crate) fn capabilities() -> (bool, bool, bool) {
    let [server, _, metadata, ..] = options();
    (server != 1, metadata != 0, server == 2)
}

pub(crate) fn progress(pct: f32) -> xp_ui::koreader::Options {
    let (rich, metadata, extended) = capabilities();
    xp_ui::koreader::Options {
        local_percentage: pct,
        smart: smart(),
        clippings: u8::from(clippings()),
        rich: u8::from(rich),
        metadata: u8::from(metadata),
        extended: u8::from(extended),
        ..Default::default()
    }
}
