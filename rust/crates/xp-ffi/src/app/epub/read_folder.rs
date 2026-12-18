use super::{app_abi, EpubSession, Text};

pub(super) fn is_in_read_folder(path: &[u8]) -> bool {
    path.starts_with(b"/read/")
}

fn decimal(mut value: u64, bytes: &mut [u8; 20]) -> &[u8] {
    let mut start = bytes.len();
    loop {
        start -= 1;
        bytes[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &bytes[start..];
        }
    }
}

impl EpubSession {
    pub(super) fn read_folder_destination(&self, source: &Text) -> Option<Text> {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.lifetime_overrides {
            return Text::receive(|sink, context| unsafe {
                (hook.destination)(hook.context, source.wire(), sink, context)
            });
        }
        let filename = source
            .bytes()
            .rsplit(|&byte| byte == b'/')
            .next()
            .unwrap_or_default();
        unsafe { (self.leaves.path_mkdir)(app_abi::Text::from_terminated(b"/read\0")) };
        let mut destination = Text::default();
        destination.assign_parts(&[b"/read/", filename]).ok()?;
        if unsafe { (self.resources.path_exists)(destination.wire()) } == 0 {
            return Some(destination);
        }
        let dot = filename
            .iter()
            .rposition(|&byte| byte == b'.')
            .unwrap_or(filename.len());
        let (base, extension) = filename.split_at(dot);
        let mut number = [0; 20];
        for suffix in 2..=99 {
            destination
                .assign_parts(&[
                    b"/read/",
                    base,
                    b" (",
                    decimal(suffix, &mut number),
                    b")",
                    extension,
                ])
                .ok()?;
            let exists = unsafe { (self.resources.path_exists)(destination.wire()) } != 0;
            if !exists || suffix == 99 {
                break;
            }
        }
        Some(destination)
    }

    pub(super) fn move_to_read_folder(&self, source: &Text, destination: &Text, _old_cache: &Text) {
        #[cfg(feature = "app-test")]
        if let Some(hook) = self.lifetime_overrides {
            unsafe {
                (hook.move_book)(
                    hook.context,
                    source.wire(),
                    destination.wire(),
                    _old_cache.wire(),
                )
            };
            return;
        }
        self.loop_log_parts(
            2,
            &[
                b"Moving finished epub: ",
                source.bytes(),
                b" -> ",
                destination.bytes(),
            ],
        );
        let moved = self
            .clipping_store()
            .and_then(|store| store.operation())
            .is_some_and(|operation| {
                operation
                    .read(|store| store.move_book_with_state(source.bytes(), destination.bytes()))
            });
        if !moved {
            self.loop_log_parts(1, &[b"Failed to move finished book to '/Read' folder"]);
        }
    }
}

pub(in crate::app) fn book_moved(
    leaves: &super::abi::XpEpubLeaves,
    from: &[u8],
    to: &[u8],
    old: &[u8],
    new: &[u8],
) {
    let source = app_abi::Text::from_bytes(from);
    let destination = app_abi::Text::from_bytes(to);
    unsafe {
        #[cfg(not(feature = "app-test"))]
        if let Some(app) = crate::app::app() {
            super::PendingSleep::moved(&mut app.sleep_sync.borrow_mut(), from, to);
        }
        super::stores::update_path(
            leaves,
            source,
            destination,
            app_abi::Text::from_bytes(old),
            app_abi::Text::from_bytes(new),
        );
        if (leaves.state_open_path)().bytes() == Some(from) {
            (leaves.state_set_open_path)(destination);
            super::stores::save_state(leaves);
        }
    }
}
