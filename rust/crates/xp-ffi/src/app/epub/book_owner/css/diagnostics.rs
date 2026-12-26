#![forbid(unsafe_code)]
use super::{super::log::message, XpEpubLeaves};

use xp_core::css::{Diagnostic, CACHE_BUFFER_BYTES, CACHE_VERSION, READ_BUFFER_BYTES};

pub(super) enum Event {
    RestoreFailed,
    Restored,
    OutputOom,
    OrderOom,
    OrderFailed,
    WriteFailed,
    BackupFailed,
    PromoteFailed,
    RollbackFailed,
    SavedComplete(usize),
    SavedPartial(usize),
    Version(u32),
    InputOom,
    LoadedComplete(usize),
    LoadedPartial(usize),
    InvalidSource,
    SourceOom,
    Parsed(usize, u32),
    HandleOom,
}

pub(super) fn transaction(leaves: &XpEpubLeaves, event: Event) {
    macro_rules! emit {
        ($severity:expr, $($argument:tt)*) => { message(leaves, $severity, b"CSS", format_args!($($argument)*)) };
    }
    match event {
        Event::RestoreFailed => emit!(1, "Failed to restore CSS cache backup"),
        Event::Restored => {
            emit!(0, "Restored CSS cache backup after interrupted replacement")
        }
        Event::OutputOom => {
            emit!(1, "OOM: cache output ({} bytes)", CACHE_BUFFER_BYTES)
        }
        Event::OrderOom => emit!(1, "OOM sorting CSS cache rules"),
        Event::OrderFailed => emit!(1, "Could not prepare cache source order"),
        Event::WriteFailed => emit!(1, "Failed to write temporary CSS cache"),
        Event::BackupFailed => emit!(1, "Failed to back up existing CSS cache"),
        Event::PromoteFailed => emit!(1, "Failed to promote temporary CSS cache"),
        Event::RollbackFailed => emit!(1, "Failed to restore previous CSS cache"),
        Event::SavedComplete(argument) => {
            emit!(0, "Saved {} rules to complete cache", argument)
        }
        Event::SavedPartial(argument) => {
            emit!(0, "Saved {} rules to partial cache", argument)
        }
        Event::Version(argument) => emit!(
            0,
            "Cache version mismatch (got {}, expected {}), removing stale cache for rebuild",
            argument,
            CACHE_VERSION
        ),
        Event::InputOom => {
            emit!(1, "OOM: cache input ({} bytes)", READ_BUFFER_BYTES)
        }
        Event::LoadedComplete(argument) => {
            emit!(0, "Loaded {} rules from complete cache", argument)
        }
        Event::LoadedPartial(argument) => {
            emit!(0, "Loaded {} rules from partial cache", argument)
        }
        Event::InvalidSource => emit!(1, "Cannot read from invalid file"),
        Event::SourceOom => {
            emit!(1, "OOM: CSS input ({} bytes)", READ_BUFFER_BYTES)
        }
        Event::Parsed(count, argument) => {
            emit!(0, "Parsed {} rules from {} bytes", count, argument);
        }
        Event::HandleOom => emit!(1, "OOM: CSS handle"),
    }
}

pub(super) fn parser(leaves: &XpEpubLeaves, event: Diagnostic, a: usize, b: usize) {
    macro_rules! emit {
        ($severity:expr, $($argument:tt)*) => { message(leaves, $severity, b"CSS", format_args!($($argument)*)) };
    }
    match event {
        Diagnostic::IndexOom => emit!(1, "OOM: selector index ({} entries)", a),
        Diagnostic::SelectorOom => emit!(1, "OOM: selector pool ({} bytes)", a),
        Diagnostic::StyleOom => emit!(1, "OOM: style pool ({} styles)", a),
        Diagnostic::SelectorLong => {
            emit!(0, "Selector too long ({} > {}), skipping", a, b)
        }
        Diagnostic::StoreLimit => {
            emit!(1, "CSS rule store limit reached at {} rules", a)
        }
        Diagnostic::StoreOom => {
            emit!(1, "OOM while growing CSS rule store at {} rules", a)
        }
        Diagnostic::InputTruncated => emit!(
            1,
            "CSS input exceeded parser buffer; cache will remain partial"
        ),
        Diagnostic::CacheFlags => emit!(0, "Invalid CSS cache flags: {}", a),
        Diagnostic::CacheCount => {
            emit!(0, "Invalid cache rule count ({} > {})", a, b)
        }
        Diagnostic::CacheSelectorLength => {
            emit!(0, "Invalid selector length in cache: {}", a)
        }
        Diagnostic::CacheDuplicate => emit!(0, "Duplicate selector in CSS cache"),
        Diagnostic::ScratchOom => emit!(1, "OOM: CSS parser scratch"),
        // Native long is signed 32-bit on both target architectures.
        Diagnostic::CacheScratchOom => {
            emit!(1, "Cache load failed ({})", a as i32)
        }
    }
}
