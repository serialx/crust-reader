"""Instrument the disposable live build only. Fail closed on drift in any hook."""
from pathlib import Path


def replace(path, old, new, count=1):
    text = path.read_text()
    if text.count(old) != count:
        raise ValueError(f'ordered hook no longer matches {path.name} ({old!r})')
    path.write_text(text.replace(old, new))


def install(base):
    host = base / 'test/cmake/xp_ffi_host.cpp'
    # JOIN4 also declares the allocator for a different fixture. Rename
    # only definitions so platform callers still pass through the observer.
    for name, first in [('malloc', 'size_t size'), ('aligned_alloc', 'size_t alignment'),
                        ('realloc', 'void* ptr'), ('free', 'void* ptr')]:
        ret = 'void' if name == 'free' else 'void*'
        replace(host, f'{ret} heap_caps_{name}({first}', f'{ret} original_{name}({first}')
    for path, number in [('lib/Serialization/PersistableStore.h', 1), ('lib/Serialization/PersistableStore.cpp', 1),
                         ('lib/KOReaderSync/KOReaderCredentialStore.cpp', 1),
                         ('src/OpdsBrowserStores.cpp', 1), ('src/RecentPhysical.cpp', 2),
                         ('src/OpdsServerStore.cpp', 3), ('lib/DeviceSecret/DeviceSecret.cpp', 4)]:
        file = base / path
        replace(file, 'std::mutex', f'ordered::Mutex<{number}>', file.read_text().count('std::mutex') or 1)
    wifi = base / 'src/WifiCredentialStore.cpp'
    replace(wifi, 'mutex.lock();', '{ mutex.lock(); ordered::emit(ordered::Lock, file ? 5 : 6); }')
    replace(wifi, 'mutex.unlock();', '{ ordered::emit(ordered::Unlock, file ? 5 : 6); mutex.unlock(); }')
    with (base / 'src/OpdsBrowserStores.cpp').open('a') as f:
        f.write('\nextern "C" bool oracle_locked(uint32_t id) { return !fileMutex(id).try_lock(); }\n')
    root = base / 'rust/crates/xp-ffi/src/settings'
    browser = root / 'browser.rs'
    replace(browser, 'self.grow(n);', '''
        ordered_rows(14, n, self.count(), self.block().capacity.load(Relaxed), self.width());
        self.grow(n);
        ordered_rows(15, self.count(), self.block().capacity.load(Relaxed), 0, 0);''')
    for file in (browser, base / 'test/settings_store/browser.rs'):
        obj = 'self' if file == browser else 'k'
        for site, before, event in [('if n == self.block().capacity.load(Relaxed)', True, 18),
                                    ('self.len().store(n + 1, Relaxed);', False, 15)]:
            site = site.replace('self', obj)
            if obj == 'k' and before:
                site = 'let grow = if n == cap'
            hook = f'ordered_rows({event}, {obj}.count(), {obj}.block().capacity.load(Relaxed), 0, 0);'
            replace(file, site, hook + site if before else site + hook)
    replace(browser, 'self.row.field(i, f as usize)', 'ordered_rows(16,f as usize,i,0,0); self.row.field(i, f as usize)')
    replace(browser, 'self.row.set(i, f as usize, b);', 'ordered_rows(16,f as usize,i,0,0); self.row.set(i, f as usize, b);')
    replace(browser, 'codec::decode(input, limit, codec::Destination::Native(p)).is_ok()',
            'let ok=codec::decode(input, limit, codec::Destination::Native(p)).is_ok();'
            'ordered_rows(16, f as usize, usize::MAX,0,0); ok')
    with browser.open('a') as f:
        f.write('\nunsafe extern "C" { safe fn ordered_rows(event:u32,a:usize,b:usize,c:usize,d:usize); }\n')
    wire = root / 'wire.rs'
    replace(wire, 'let input = &mut *ctx.cast::<Input>();',
            'ordered_field(0, p); let input = &mut *ctx.cast::<Input>();', 2)
    replace(wire, '(*ctx.cast::<Output>()).put', 'ordered_field(1, p); (*ctx.cast::<Output>()).put')
    with wire.open('a') as f:
        f.write("""
unsafe extern "C" {
    fn ordered_field(op: u32, path: *const JsonPath);
    // Only numeric metadata crosses this observer boundary.
    pub(crate) safe fn ordered_vector(step: usize, n: usize, len: usize, capacity: usize, width: usize);
}
""")
    # Follow reserve sites when the codec moves between store modules.
    for file in sorted(root.glob('*.rs')):
        n = file.read_text().count('.try_reserve_exact(')
        if not n:
            continue
        replace(file, '.try_reserve_exact(', '.ordered_reserve(', n)
        with file.open('a') as f:
            f.write('\nuse crate::ordered_probe::Measure;\n')
    with (root.parent / 'lib.rs').open('a') as f:
        body = (Path(__file__).parent / 'trace.rs').read_text()
        f.write('\nmod ordered_probe {\n' + body + '}\n')

    # The row probe bypasses only the app-test web observer, which otherwise
    # introduces a row lock before every save. Leave existing ABI pins intact.
    wifi = root / 'wifi.rs'
    replace(wifi, 'if with_rows(|s| s.observer.is_some())', 'if !oracle_row_case() && with_rows(|s| s.observer.is_some())')
    replace(wifi, 'if !test_mutation(', 'if !oracle_row_case() && !test_mutation(', 2)
    with wifi.open('a') as f:
        f.write('\nunsafe extern "C" { safe fn oracle_row_case() -> bool; }\n')
    recent = root / 'recent.rs'
    replace(recent, 'row.push(j, slice(json.text(&root.field(i, key))))?;',
            'let value = slice(json.text(&root.field(i, key))); oracle_copy(i, j); row.push(j, value)?;')
    with recent.open('a') as f:
        f.write('\nunsafe extern "C" { safe fn oracle_copy(i: usize, j: usize); }\n')
    with (root.parent / 'app/wifi.rs').open('a') as f:
        f.write('\n' + (Path(__file__).parent / 'readers.rs').read_text())
