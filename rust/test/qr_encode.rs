// SAFETY(unsafe_code): The injected encoder borrows the payload and initializes the packed grid on success.
impl Drawing<'_> {
    fn fixture_header(&self, rect: Rect) {
        // SAFETY: The title is borrowed only during the synchronous callback.
        unsafe {
            let title = self.services.translate(xp_core::i18n::ids::STR_DISPLAY_QR);
            (self.physical.header)(rect, title, 0)
        }
    }

    fn fixture_footer(&self, clip: Rect, labels: &[abi::Text; 4]) {
        // SAFETY: All four labels stay live through the callback.
        unsafe { (self.physical.utility_footer)(clip, labels.as_ptr()) }
    }

    fn encode_fixture(
        &self,
        payload: &[u8],
        version: u8,
        bitmap: Option<&crate::app::resources::Buffer>,
        bytes: usize,
    ) -> bool {
        let Some(encode) = self.physical.qr else {
            return false;
        };
        let bits = bitmap.map_or(core::ptr::null_mut(), crate::app::resources::Buffer::as_ptr);
        // SAFETY: The fixture receives exactly the allocation extent or a null pointer on refusal.
        unsafe { encode(abi::Text::from_bytes(payload), version, bits, bytes) }
    }
}
