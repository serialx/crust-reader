#![deny(unsafe_code)]
#![cfg_attr(not(feature = "app-test"), forbid(unsafe_code))]
//! The stylesheet rules of one book on the card.
//!
//! A save writes a temporary file, keeps the old file as a backup and publishes last, so that a
//! power loss leaves either the old rules or the new ones.
extern crate alloc;

use super::{writer::io::FileSlot, Text, XpEpubLeaves};
use crate::{
    app::{abi, epub::leaves::Bytes},
    css::{CacheReader, Css},
};
use alloc::{boxed::Box, collections::TryReserveError, vec::Vec};
use xp_core::css::{
    Diagnostic, Diagnostics, Error, Faces, ParseResult, Store, Stream, CACHE_BUFFER_BYTES,
    CACHE_VERSION, MAX_CACHE_KEY_BYTES, MAX_RULES, READ_BUFFER_BYTES, SELECTOR_CAP, WIRE_BYTES,
};

mod diagnostics;
use diagnostics::Event;
mod files;
#[cfg(feature = "app-test")]
#[path = "../test_support/book_css_files.rs"]
mod files_tests;
#[cfg(feature = "app-test")]
#[path = "../test_support/book_css.rs"]
mod tests;
pub(super) use files::{discover, parse_files};

/// One stylesheet cache: a directory and the services that reach the card.
#[derive(Clone, Copy)]
pub(in crate::app::epub) struct CssCache<'a> {
    pub directory: &'a Text,
    pub resources: &'static abi::Resources,
    pub leaves: &'static XpEpubLeaves,
}

#[derive(Clone, Copy)]
enum Name {
    Rules,
    Temporary,
    Backup,
    Faces,
}

/// What a rule file holds, read without loading it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app::epub) enum Saved {
    Missing,
    Complete,
    Partial,
    Invalid,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::app::epub) enum LoadError {
    LowMemory,
    Invalid,
}

impl From<Error> for LoadError {
    fn from(error: Error) -> Self {
        match error {
            Error::OutOfMemory => Self::LowMemory,
            Error::Limit | Error::Invalid => Self::Invalid,
        }
    }
}

/// The result of parsing source stylesheets. The worst one counts.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::app::epub) enum Parsed {
    Complete,
    Partial,
    Failed,
}

#[derive(Clone, Copy)]
enum SaveError {
    Open,
    OutputMemory,
    OrderMemory,
    Order,
    Write,
    Faces,
    Backup,
    Promote,
}

impl CssCache<'_> {
    fn report(&self, event: Event) {
        diagnostics::transaction(self.leaves, event)
    }
    fn path(&self, name: Name) -> Option<Text> {
        let suffix: &[u8] = match name {
            Name::Rules => b"/css_rules.cache",
            Name::Temporary => b"/css_rules.cache.tmp",
            Name::Backup => b"/css_rules.cache.bak",
            Name::Faces => b"/css_fonts.cache",
        };
        let mut path = Text::default();
        path.assign_parts(&[self.directory.bytes(), suffix]).ok()?;
        Some(path)
    }

    fn exists(&self, name: Name) -> bool {
        self.path(name)
            .is_some_and(|path| self.resources.exists(&path))
    }

    fn remove(&self, name: Name) -> bool {
        self.path(name)
            .is_some_and(|path| self.leaves.remove(&path))
    }

    fn rename(&self, from: Name, to: Name) -> bool {
        let (Some(from), Some(to)) = (self.path(from), self.path(to)) else {
            return false;
        };
        self.leaves.rename(&from, &to)
    }

    fn open(&self, name: Name, write: bool) -> Option<FileSlot> {
        FileSlot::opened(self.leaves, &self.path(name)?, write, c"CSS")
    }

    fn buffer(&self, length: usize) -> Option<Bytes> {
        Bytes::zeroed(self.resources, abi::MEMORY_DEFAULT, length)
    }

    /// Puts the backup back when a save stopped between its two renames.
    fn restore(&self) -> bool {
        if self.exists(Name::Rules) {
            return true;
        }
        if !self.exists(Name::Backup) {
            return false;
        }
        let restored = self.rename(Name::Backup, Name::Rules);
        if restored {
            self.report(Event::Restored);
        } else {
            self.report(Event::RestoreFailed);
        }
        restored
    }

    pub(super) fn delete(&self) {
        if self.exists(Name::Rules) {
            self.remove(Name::Rules);
        }
        self.remove(Name::Faces);
        self.remove(Name::Temporary);
        self.remove(Name::Backup);
    }

    pub(super) fn inspect(&self) -> Saved {
        if self.directory.is_empty() || !(self.exists(Name::Rules) || self.restore()) {
            return Saved::Missing;
        }
        self.open(Name::Rules, false)
            .and_then(|mut file| scan(&mut file))
            .unwrap_or(Saved::Invalid)
    }

    /// Replaces `rules` with the saved ones.
    pub(in crate::app::epub) fn load(&self, rules: &mut Option<Box<Css>>) -> Result<(), LoadError> {
        if self.directory.is_empty() {
            return Err(LoadError::Invalid);
        }
        let mut file = self
            .open(Name::Rules, false)
            .or_else(|| self.restore().then(|| self.open(Name::Rules, false))?)
            .ok_or(LoadError::Invalid)?;
        *rules = None;
        let version = file.read_array::<1>().unwrap_or_default();
        if version != [CACHE_VERSION] {
            self.report(Event::Version(u32::from(version[0])));
            drop(file);
            self.remove(Name::Rules);
            return Err(LoadError::Invalid);
        }
        let mut css = Css::new().ok_or_else(|| {
            self.report(Event::HandleOom);
            LoadError::LowMemory
        })?;
        let mut buffer = self.buffer(READ_BUFFER_BYTES).ok_or_else(|| {
            self.report(Event::InputOom);
            LoadError::LowMemory
        })?;
        let partial = self.read_rules(&mut file, &mut buffer, &mut css.store)?;
        if self.exists(Name::Faces) {
            if !file.close() {
                return Err(LoadError::Invalid);
            }
            file = self.open(Name::Faces, false).ok_or(LoadError::Invalid)?;
            read_faces(&mut file, &mut buffer, &mut css.store.faces).ok_or(LoadError::Invalid)?;
        }
        let count = css.store.rule_count();
        if partial {
            self.report(Event::LoadedPartial(count));
        } else {
            self.report(Event::LoadedComplete(count));
        }
        *rules = Some(css);
        Ok(())
    }

    fn read_rules(
        &self,
        file: &mut FileSlot,
        buffer: &mut [u8],
        store: &mut Store,
    ) -> Result<bool, LoadError> {
        let report = |event, a, b| diagnostics::parser(self.leaves, event, a, b);
        let diagnostics = Diagnostics(Some(&report));
        let mut reader = CacheReader::new(&diagnostics)?;
        reader.feed(store, &[CACHE_VERSION], &diagnostics)?;
        while file.available() != 0 {
            let count = file.read_some(buffer).ok_or(LoadError::Invalid)?;
            reader.feed(store, &buffer[..count], &diagnostics)?;
        }
        Ok(reader.finish(&diagnostics)?)
    }

    /// Adds the rules of one source file. `sheet` is its path in the book.
    fn parse(&self, rules: &mut Option<Box<Css>>, file: &mut FileSlot, sheet: &[u8]) -> Parsed {
        if rules.is_none() {
            *rules = Css::new();
        }
        let Some(css) = rules else {
            self.report(Event::HandleOom);
            return Parsed::Partial;
        };
        let Some(mut buffer) = self.buffer(READ_BUFFER_BYTES) else {
            self.report(Event::SourceOom);
            return Parsed::Partial;
        };
        let report = |event, a, b| diagnostics::parser(self.leaves, event, a, b);
        let diagnostics = Diagnostics(Some(&report));
        let stream = crate::css::boxed(Stream::default());
        let Some(mut stream) = stream.and_then(|mut stream| stream.prepare().ok().map(|()| stream))
        else {
            diagnostics.emit(Diagnostic::ScratchOom, 0, 0);
            css.store.stop_growth();
            return Parsed::Partial;
        };
        let mut complete = true;
        let mut total = 0u32;
        while file.available() != 0 {
            let Some(count) = file.read_some(&mut buffer) else {
                complete = false;
                break;
            };
            total = total.wrapping_add(count as u32);
            stream.feed_source(&mut css.store, &buffer[..count], &diagnostics, sheet);
        }
        let result = stream.finish_with_diagnostics(&mut css.store, &diagnostics);
        self.report(Event::Parsed(css.store.rule_count(), total));
        match result {
            ParseResult::Complete if complete => Parsed::Complete,
            ParseResult::Error if complete => Parsed::Failed,
            _ => Parsed::Partial,
        }
    }

    pub(super) fn save(&self, rules: Option<&Css>, complete: bool) -> bool {
        let mut file = FileSlot::new();
        let error = match self.publish(&mut file, rules, complete) {
            Ok(count) => {
                if complete {
                    self.report(Event::SavedComplete(count));
                } else {
                    self.report(Event::SavedPartial(count));
                }
                return true;
            }
            Err(error) => error,
        };
        match error {
            SaveError::Open => return false,
            SaveError::Faces => {}
            SaveError::OutputMemory => self.report(Event::OutputOom),
            SaveError::OrderMemory => self.report(Event::OrderOom),
            SaveError::Order => self.report(Event::OrderFailed),
            SaveError::Write => self.report(Event::WriteFailed),
            SaveError::Backup => self.report(Event::BackupFailed),
            SaveError::Promote => self.report(Event::PromoteFailed),
        }
        file.close();
        self.remove(Name::Temporary);
        if matches!(error, SaveError::Promote)
            && self.exists(Name::Backup)
            && !self.rename(Name::Backup, Name::Rules)
        {
            self.report(Event::RollbackFailed);
        }
        false
    }

    fn publish(
        &self,
        file: &mut FileSlot,
        rules: Option<&Css>,
        complete: bool,
    ) -> Result<usize, SaveError> {
        if self.directory.is_empty() {
            return Err(SaveError::Open);
        }
        self.remove(Name::Temporary);
        *file = self.open(Name::Temporary, true).ok_or(SaveError::Open)?;
        let mut buffer = self
            .buffer(CACHE_BUFFER_BYTES)
            .ok_or(SaveError::OutputMemory)?;
        let count = write_rules(self, file, &mut buffer, rules, complete)?;
        if !file.close() {
            return Err(SaveError::Write);
        }
        if !self.save_faces(rules.map(|css| &css.store.faces)) {
            return Err(SaveError::Faces);
        }
        if self.exists(Name::Rules) {
            self.remove(Name::Backup);
            if !self.rename(Name::Rules, Name::Backup) {
                return Err(SaveError::Backup);
            }
        }
        if !self.rename(Name::Temporary, Name::Rules) {
            return Err(SaveError::Promote);
        }
        self.remove(Name::Backup);
        Ok(count)
    }

    // Publish the rules last. No previous rules or backup may refer to a half-written font list.
    fn save_faces(&self, faces: Option<&Faces>) -> bool {
        let faces = faces.filter(|faces| faces.count != 0);
        let old = self.exists(Name::Faces);
        if faces.is_none() && !old {
            return true;
        }
        let gone = |name| !self.exists(name) || self.remove(name);
        if !gone(Name::Backup) || !gone(Name::Rules) || (old && !self.remove(Name::Faces)) {
            return false;
        }
        let Some(faces) = faces else { return true };
        let Some(mut file) = self.open(Name::Faces, true) else {
            return false;
        };
        file.write_all(&[CACHE_VERSION, faces.count])
            && faces
                .records()
                .chunks(CACHE_BUFFER_BYTES)
                .all(|chunk| file.write_all(chunk))
            && file.close()
    }
}

fn scan(file: &mut FileSlot) -> Option<Saved> {
    if file.read_array::<1>()? != [CACHE_VERSION] {
        return None;
    }
    let [flags] = file.read_array()?;
    if flags > 1 {
        return None;
    }
    let count = u16::from_le_bytes(file.read_array()?);
    if usize::from(count) > MAX_RULES {
        return None;
    }
    if flags == 0 {
        return Some(Saved::Complete);
    }
    let mut selectors = 0;
    for _ in 0..count {
        let length = usize::from(u16::from_le_bytes(file.read_array()?));
        if length == 0 || length > MAX_CACHE_KEY_BYTES {
            return None;
        }
        selectors += length;
        let record = (length + WIRE_BYTES) as u32;
        if selectors > SELECTOR_CAP || file.available() < record || !file.skip(record) {
            return None;
        }
    }
    (file.available() == 0).then_some(Saved::Partial)
}

fn read_faces(file: &mut FileSlot, buffer: &mut [u8], faces: &mut Faces) -> Option<()> {
    if file.read_array::<1>()? != [CACHE_VERSION] {
        return None;
    }
    let [count] = file.read_array()?;
    if !(1..=32).contains(&count) {
        return None;
    }
    for _ in 0..count {
        let family = file.read_array()?;
        let [flags] = file.read_array()?;
        let [length] = file.read_array()?;
        let href = buffer.get_mut(..usize::from(length))?;
        if length == 0 || !file.read_exact(href) {
            return None;
        }
        faces
            .append(u32::from_le_bytes(family), flags, b"", href)
            .ok()?;
    }
    (file.available() == 0).then_some(())
}

fn write_rules(
    cache: &CssCache,
    file: &mut FileSlot,
    buffer: &mut [u8],
    rules: Option<&Css>,
    complete: bool,
) -> Result<usize, SaveError> {
    let write = |file: &mut FileSlot, bytes: &[u8]| {
        file.write_all(bytes).then_some(()).ok_or(SaveError::Write)
    };
    let count = rules.map_or(0, |css| css.store.rule_count());
    if rules.is_none() {
        write(file, &[CACHE_VERSION, u8::from(!complete), 0, 0])?;
        return Ok(0);
    }
    let bytes = count.checked_mul(2).ok_or(SaveError::OrderMemory)?;
    let mut allocation = cache.buffer(bytes.max(1)).ok_or(SaveError::OrderMemory)?;
    let order = allocation
        .words()
        .get_mut(..count)
        .ok_or(SaveError::OrderMemory)?;
    if let Some(css) = rules {
        css.store.cache_order(order).map_err(|_| SaveError::Order)?;
    }
    let [low, high] = (count as u16).to_le_bytes();
    write(file, &[CACHE_VERSION, u8::from(!complete), low, high])?;
    for (css, &rule) in rules
        .iter()
        .flat_map(|css| order.iter().map(move |rule| (css, rule)))
    {
        let length = css
            .store
            .cache_record(rule, buffer)
            .map_err(|_| SaveError::Write)?;
        write(file, &buffer[..length])?;
    }
    Ok(count)
}
