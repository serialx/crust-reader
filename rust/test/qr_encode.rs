// SAFETY(unsafe_code): Fixture observers borrow the same terminated labels,
// command and initialized packed grid only while the physical adapter is live.
use super::{abi, Physical, Rect};
use crate::app::resources::{Buffer, Label};

impl Physical {
    pub(in super::super) fn delete_key(
        leaves: &crate::app::epub::abi::XpEpubLeaves,
        command: &xp_ui::scene::Command,
        clip: Rect,
    ) {
        // SAFETY: The owner supplies its static icon callback.
        unsafe { (leaves.child_list_icon)(3, command.rect, clip, command.paint) }
    }

    pub(in super::super) fn qr_header(&self, rect: Rect, services: &abi::Resources) {
        let title = services.label(xp_core::i18n::ids::STR_DISPLAY_QR);
        // SAFETY: The terminated title stays live during the observation.
        unsafe { (self.header)(rect, title.wire(), 0) }
    }

    pub(in super::super) fn qr_footer(&self, _: &abi::Resources, clip: Rect, back: Label<'_>) {
        let mut labels = [abi::Text::from_terminated(b"\0"); 4];
        labels[0] = back.wire();
        // SAFETY: The four labels stay live during the observation.
        unsafe { (self.utility_footer)(clip, labels.as_ptr()) }
    }

    pub(in super::super) fn grid<'a>(
        &self,
        services: &'static abi::Resources,
        payload: &[u8],
        version: u8,
        bitmap: Option<&'a mut Buffer>,
        bytes: usize,
    ) -> Option<&'a [u8]> {
        extern "C" fn refused(_: usize) {}
        let observe = self.qr?;
        // SAFETY: The observer sees a null pointer on refusal or a fully encoded grid.
        // It may reject but never replaces the encoder or edits the returned bytes.
        let grid =
            crate::app::qr::encode(services, payload, version, bitmap, bytes, refused, refused);
        let bits = grid.map_or(core::ptr::null_mut(), |bits| bits.as_ptr().cast_mut());
        let accepted = unsafe { observe(abi::Text::from_bytes(payload), version, bits, bytes) };
        grid.filter(|_| accepted)
    }
}
