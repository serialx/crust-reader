// SAFETY(unsafe_code): The UI owner publishes into the SDK pool and returns only scalars.
//! Live UI metrics. Call once at the original theme refresh, then pass the
//! result down through that layout. A later refresh can publish different values.

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub space_xs: i16,
    pub space_sm: i16,
    pub space_md: i16,
    pub space_lg: i16,
    pub min_touch_size: i16,
    pub row_height: i16,
    pub gap: i16,
    pub inset: i16,
    pub padding: i16,
    pub radius: u8,
    pub selection: u8,
    pub bold: bool,
    pub control_radius: u8,
}

// SAFETY: xp_theme_tokens.h accepts every body line height. The caller gets
// a value independent of both native slots, with no borrowed storage.
unsafe extern "C" {
    #[link_name = "xp_native_theme_tokens"]
    pub(crate) safe fn refresh(body: i16) -> Tokens;
}
