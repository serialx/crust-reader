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
    bridge = base / 'lib/Serialization/StoreBridge.h'
    replace(bridge, 'self.values.reserve(index)', 'ordered::reserve(self.values, index)')
    replace(bridge, 'self.values.push_back(', 'ordered::push(self.values, ', 2)
    replace(bridge, 'return lookup(this, row, id);',
            'ordered::emit(ordered::Row, id, row); return lookup(this, row, id);')
    for path, rows in [('OpdsBrowserStores', 'Stores::tokens()'), ('OpdsServerStore', 'OpdsStorage::rows()')]:
        file = base / f'src/{path}.cpp'
        replace(file, rows + '.reserve(n)', f'ordered::reserve({rows}, n)')
        replace(file, rows + '.push_back(', f'ordered::push({rows}, ')
    replace(base / 'src/OpdsServerStore.cpp', 'servers.push_back(server)', 'ordered::push(servers, server)')
    replace(base / 'src/LcpPassphraseStore.cpp', 'entries.push_back(Entry{', 'ordered::push(entries, Entry{')
    replace(base / 'src/OpdsBrowserStores.cpp', 'rows.push_back({std::string',
            'ordered::push(rows, std::remove_reference_t<decltype(rows)>::value_type{std::string')
    root = base / 'rust/crates/xp-ffi/src/settings'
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
