#![allow(unsafe_code)]
use super::*;

#[no_mangle]
pub extern "C" fn xp_epub_test_css_diagnostic(leaves: &XpEpubLeaves, event: u32, a: u32, b: u32) {
    use Diagnostic::*;
    let events = [
        IndexOom,
        SelectorOom,
        StyleOom,
        SelectorLong,
        StoreLimit,
        StoreOom,
        InputTruncated,
        CacheFlags,
        CacheCount,
        CacheSelectorLength,
        CacheDuplicate,
        ScratchOom,
        CacheScratchOom,
    ];
    if let Some(&event) = events.iter().find(|&&e| e as u32 == event) {
        diagnostics::parser(leaves, event, a as usize, b as usize);
    }
}

#[no_mangle]
pub extern "C" fn xp_epub_test_css_transaction_diagnostic(
    _resources: &abi::Resources,
    leaves: &XpEpubLeaves,
    event: u32,
    value: u32,
) {
    use Event::*;
    let event = match event {
        0 => RestoreFailed,
        1 => Restored,
        2 => OutputOom,
        3 => OrderOom,
        4 => OrderFailed,
        5 => WriteFailed,
        6 => BackupFailed,
        7 => PromoteFailed,
        8 => RollbackFailed,
        9 => SavedComplete(value as usize),
        10 => SavedPartial(value as usize),
        11 => Version(value),
        12 => InputOom,
        13 => LoadedComplete(value as usize),
        14 => LoadedPartial(value as usize),
        15 => InvalidSource,
        16 => SourceOom,
        17 => Parsed(0, value),
        18 => HandleOom,
        _ => return,
    };
    diagnostics::transaction(leaves, event);
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_css(
    resources: &'static abi::Resources,
    leaves: &'static XpEpubLeaves,
    cache_path: abi::Text,
    source_path: abi::Text,
    kind: u8,
    complete: u8,
) -> u64 {
    let (Some(cache_path), Some(source_path)) = (unsafe { cache_path.bytes() }, unsafe {
        source_path.bytes()
    }) else {
        return u64::MAX;
    };
    let (Ok(cache_path), Ok(source_path)) = (Text::copy(cache_path), Text::copy(source_path))
    else {
        return u64::MAX;
    };
    let mut owner = None;
    let cache = CssCache {
        directory: &cache_path,
        resources,
        leaves,
    };
    let result = match kind {
        0 => {
            let Some(mut source) = FileSlot::opened(leaves, &source_path, false, c"EBP") else {
                return u64::MAX;
            };
            let result = cache.parse(&mut owner, &mut source, b"");
            if result != Parsed::Complete {
                return result as u64 + 10;
            }
            u32::from(cache.save(owner.as_deref(), complete != 0))
        }
        1 => match cache.load(&mut owner) {
            Ok(()) => 0,
            Err(LoadError::LowMemory) => 1,
            Err(LoadError::Invalid) => 2,
        },
        2 => cache.inspect() as u32,
        3 => {
            cache.delete();
            0
        }
        4 => u32::from(cache.restore()),
        _ => return u64::MAX,
    };
    let count = owner.as_ref().map_or(0, |owner| owner.store.rule_count());
    u64::from(result) | ((count as u64) << 32)
}
