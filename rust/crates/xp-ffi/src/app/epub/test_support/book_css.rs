use super::*;

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_css_diagnostic(
    leaves: &'static XpEpubLeaves,
    event: u32,
    a: u32,
    b: u32,
) {
    diagnostics::parser(leaves, event, a, b);
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_css_transaction_diagnostic(
    resources: &'static abi::Resources,
    leaves: &'static XpEpubLeaves,
    event: u32,
    value: u32,
) {
    let _ = resources;
    diagnostics::transaction(leaves, event, value);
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
