#![allow(unsafe_code)]
use super::chapter_view::ChapterBook;
use crate::app::{
    epub::{session_book, ResourceAccess},
    resources::Text,
};

pub(super) struct GuardedBook<'a, 'b>(pub(super) &'a ResourceAccess<'b>);
impl ChapterBook for GuardedBook<'_, '_> {
    fn count(&self) -> Option<i32> {
        self.0
            .owner
            .book(self.0)
            .map(|book| unsafe { session_book::toc_count(book.as_ptr()) })
    }
    fn label(&mut self, index: i32, text: &mut Text) -> bool {
        let Some(book) = self.0.owner.book(self.0) else {
            return false;
        };
        let mut called = false;
        let ok = session_book::with_toc(book, index, |item| {
            called = true;
            let Some(title) = item.title else {
                return false;
            };
            let spaces = usize::try_from(item.level.saturating_sub(1).max(0))
                .unwrap_or(0)
                .saturating_mul(2);
            text.assign_indented(spaces, title).is_ok()
        });
        if !called {
            // An unavailable label must not reject the list or trigger an idle retry.
            text.clear();
            return true;
        }
        ok
    }
}
