#![forbid(unsafe_code)]
//! The stylesheets of one EPUB: find them, parse each one once and save the rules.
use super::super::{
    items::Items,
    log::{message, with_bytes, with_tail},
    zip::Archive,
};
use super::{Box, Css, CssCache, FileSlot, Parsed, Text, Vec, XpEpubLeaves};
use super::{Bytes, TryReserveError};
use xp_core::{book::residual, epub::cache::sort_legacy_slice};

const MIN_FREE_HEAP: u32 = 65_536;
const MAX_SHEET_BYTES: u32 = 131_072;
const COPY_BYTES: usize = 1024;

macro_rules! log {
    ($leaves:expr, $severity:expr, $($argument:tt)*) => {
        message($leaves, $severity, b"EBP", format_args!($($argument)*))
    };
}

/// Adds the stylesheets that the package document does not name.
/// False when the ZIP listing is incomplete: then the rules may not be parsed or saved.
pub(in super::super) fn discover(
    items: &Items<'_>,
    archive: Option<&mut Archive<'_>>,
    base: &[u8],
    paths: &mut Vec<Text>,
) -> Result<bool, TryReserveError> {
    let mut added = Ok(());
    let visit = |name: &[u8], _: &_| {
        if name.starts_with(base)
            && residual::extension(name, b".css")
            && !paths.iter().any(|p| p.bytes() == name)
        {
            let found = b"Discovered CSS file via ZIP enumeration: ";
            with_bytes(items.leaves, 0, b"EBP", &[found, name], format_args!(""));
            added = Text::copy(name).and_then(|path| {
                paths.try_reserve(1)?;
                paths.push(path);
                Ok(())
            });
        }
        added.is_ok()
    };
    let complete = match archive {
        Some(shared) => shared.enumerate_until(visit),
        None => Archive::new(items.path, items.resources, items.leaves).enumerate_until(visit),
    };
    if !complete {
        log!(
            items.leaves,
            1,
            "Failed to enumerate ZIP file paths for CSS discovery"
        );
    }
    added.map(|()| complete)
}

/// Parses every stylesheet and saves the rules.
/// `keep_partial` keeps an earlier partial file when this run is partial too.
pub(in super::super) fn parse_files(
    items: &Items<'_>,
    paths: &[Text],
    cache: CssCache<'_>,
    keep_partial: bool,
) -> Parsed {
    let leaves = items.leaves;
    if paths.is_empty() {
        log!(
            leaves,
            0,
            "No CSS files to parse, but CssParser created for inline styles"
        );
    }
    log!(leaves, 0, "CSS files to parse: {}", paths.len());
    let mut entries = None;
    if paths.len() > 1 {
        entries = checksums(items, paths);
        if entries.is_none() {
            log!(
                leaves,
                1,
                "Insufficient heap for CSS deduplication; parsing every stylesheet"
            );
        }
    }
    let entries = entries.as_deref().unwrap_or_default().as_chunks::<24>().0;
    let mut rules = None;
    let mut result = Parsed::Complete;
    let mut duplicates = 0;
    for (index, path) in paths.iter().enumerate() {
        if duplicate(entries, index) {
            duplicates += 1;
        } else {
            result = result.max(parse_file(items, path, cache, &mut rules));
        }
    }
    let count = rules.as_ref().map_or(0, |css| css.store.rule_count());
    let complete = result == Parsed::Complete;
    if result == Parsed::Failed {
        log!(
            leaves,
            1,
            "CSS parse failed; preserving any previous cache for a later retry"
        );
    } else if !complete && count == 0 {
        log!(
            leaves,
            1,
            "CSS parsing stopped before any usable rules were loaded; cache will not be replaced"
        );
        result = Parsed::Failed;
    } else if !complete && keep_partial {
        log!(
            leaves,
            0,
            "CSS retry remained partial; preserving the previous partial cache"
        );
    } else if !cache.save(rules.as_deref(), complete) {
        log!(leaves, 1, "Failed to save CSS rules to cache");
        result = Parsed::Failed;
    } else {
        log!(
            leaves,
            0,
            "Loaded {} CSS style rules from {} files ({} identical duplicates skipped, {})",
            count,
            paths.len(),
            duplicates,
            if complete { "complete" } else { "partial" }
        );
    }
    result
}

/// The temporary copy of one stylesheet. Dropping it closes and removes the file.
struct Copy {
    path: Text,
    file: FileSlot,
    leaves: &'static XpEpubLeaves,
}

impl Copy {
    fn create(cache: CssCache<'_>) -> Option<Self> {
        let mut path = Text::default();
        path.assign_parts(&[cache.directory.bytes(), b"/.tmp.css"])
            .ok()?;
        let file = FileSlot::opened(cache.leaves, &path, true, c"EBP")?;
        Some(Self {
            path,
            file,
            leaves: cache.leaves,
        })
    }

    fn reopen(&mut self) -> bool {
        self.file.close();
        self.file.open(self.leaves, &self.path, false, c"EBP")
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.file.close();
        self.leaves.remove(&self.path);
    }
}

fn parse_file(
    items: &Items<'_>,
    path: &Text,
    cache: CssCache<'_>,
    rules: &mut Option<Box<Css>>,
) -> Parsed {
    let leaves = items.leaves;
    let name = path
        .bytes()
        .split(|&byte| byte == 0)
        .next()
        .unwrap_or_default();
    with_bytes(
        leaves,
        0,
        b"EBP",
        &[b"Parsing CSS file: ", name],
        format_args!(""),
    );
    let free = leaves.free_heap();
    if free < MIN_FREE_HEAP {
        let text = format_args!(
            "Insufficient heap for CSS parsing ({} bytes free, need 65536), skipping: ",
            free
        );
        with_tail(leaves, 1, b"EBP", text, &[name]);
        return Parsed::Partial;
    }
    let size = items.size(path.bytes()).unwrap_or(0);
    if size > MAX_SHEET_BYTES {
        let text = format_args!(
            "CSS file too large ({} bytes > 131072 max), skipping: ",
            size
        );
        with_tail(leaves, 1, b"EBP", text, &[name]);
        return Parsed::Partial;
    }
    let Some(mut copy) = Copy::create(cache) else {
        log!(leaves, 1, "Could not create temp CSS file");
        return Parsed::Failed;
    };
    if !items.copy_to(path.bytes(), COPY_BYTES, &mut copy.file) {
        with_bytes(
            leaves,
            1,
            b"EBP",
            &[b"Could not read CSS file: ", name],
            format_args!(""),
        );
        return Parsed::Failed;
    }
    if !copy.reopen() {
        log!(leaves, 1, "Could not open temp CSS file for reading");
        return Parsed::Failed;
    }
    cache.parse(rules, &mut copy.file, path.bytes())
}

// Keep the native 24-byte allocation per sheet in DEFAULT memory. It only
// guarantees four-byte alignment, so borrow byte records, never a u64 slice.
type Entry = [u8; 24];
fn duplicate(entries: &[Entry], index: usize) -> bool {
    let Some(current) = entries.get(index) else {
        return false;
    };
    let key = &current[8..16];
    key != [0; 8] && entries[..index].iter().any(|prior| &prior[8..16] == key)
}

fn checksums(items: &Items<'_>, paths: &[Text]) -> Option<Bytes> {
    let size = paths.len().checked_mul(core::mem::size_of::<Entry>())?;
    let mut allocation = Bytes::zeroed(items.resources, super::abi::MEMORY_DEFAULT, size)?;
    let entries = allocation.as_chunks_mut::<24>().0;
    // Big endian lets the byte slices compare in numeric order. These records never leave RAM.
    for (index, (entry, path)) in entries.iter_mut().zip(paths).enumerate() {
        entry[..8].copy_from_slice(&xp_core::fnv1a64(path.bytes()).to_be_bytes());
        entry[16..].copy_from_slice(&(index as u64).to_be_bytes());
    }
    sort_legacy_slice(entries, |a, b| a[..8] < b[..8]).ok()?;
    Archive::new(items.path, items.resources, items.leaves).enumerate(|name, entry| {
        if !residual::extension(name, b".css") {
            return;
        }
        let hash = xp_core::fnv1a64(name).to_be_bytes();
        let first = entries.partition_point(|e| e[..8] < hash[..]);
        for candidate in entries[first..].iter_mut().take_while(|e| e[..8] == hash) {
            let Some(index) = candidate.last_chunk::<8>() else {
                break;
            };
            let index = u64::from_be_bytes(*index) as usize;
            if paths.get(index).is_some_and(|path| path.bytes() == name) {
                candidate[8..12].copy_from_slice(&entry.crc32.to_ne_bytes());
                candidate[12..16].copy_from_slice(&entry.compressed_size.to_ne_bytes());
                break;
            }
        }
    });
    sort_legacy_slice(entries, |a, b| a[16..] < b[16..]).ok()?;
    Some(allocation)
}
