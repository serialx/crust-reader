"""Disposable host hooks for the storage and codec boundaries. No payloads."""
from trace_hooks import replace


def install(base):
    lib = base / 'lib/Serialization'
    storage = lib / 'PersistableStore.cpp'
    for original, kind, path in [
        ('*data = Storage.readFile(path);', 'ReadPath', 'path'),
        ('return Storage.writeFile(path, *data);', 'WritePath', 'path'),
        ('return Storage.writeFile(owner.path, owner.bytes);', 'WritePath', 'owner.path'),
    ]:
        marker = f'ordered::leaf(ordered::{kind}, ordered::tag({path}));'
        replace(storage, original, '{ ' + marker + ' ' + original + ' }')
    replace(storage, 'new (p) String();', 'ordered::leaf(ordered::InitDocument); new (p) String();')
    replace(storage, 'p->~String();', 'ordered::leaf(ordered::DestroyDocument); p->~String();')

    native = lib / 'ObfuscationUtils.cpp'
    replace(native, '#include "ObfuscationUtils.h"', '#include "ObfuscationUtils.h"\n#include "HalStorage.h"')
    replace(native, 'esp_efuse_mac_get_default(value.data());',
            'ordered::leaf(ordered::Mac, value.size()); esp_efuse_mac_get_default(value.data());')
    replace(native, 'return key.data();', 'ordered::leaf(ordered::Key, key.size()); return key.data();')
    replace(native, 'value->resize(size);', '''
        ordered::leaf(ordered::Resize, size, value->size(), value->capacity());
        value->resize(size);
        ordered::leaf(ordered::Resized, value->size(), value->capacity());''')
    for operation, kind in [('encode', 'ordered::Encode'), ('decode', 'dst ? ordered::Decode : ordered::Query')]:
        call = f'mbedtls_base64_{operation}(dst, cap, n, src, len)'
        replace(native, f'return {call};', f'''
            const auto kind = {kind};
            const bool refuse = ordered::leaves && card::fault ==
                (kind == ordered::Query ? "query" : "{operation}");
            const int rc = refuse ? -44 : {call};
            ordered::leaf(kind, len, cap, rc == 0 || rc == -42 ? *n : 0, static_cast<uint32_t>(rc));
            return rc;''')

    root = base / 'rust/crates/xp-ffi/src/settings'
    wire = root / 'wire.rs'
    replace(wire, 'if text.ordered_reserve(maximum + 1).is_err()',
            'ordered_scratch(0, maximum + 1); if text.ordered_reserve(maximum + 1).is_err()')
    replace(wire, 'ptr::drop_in_place(storage.cast::<Input>());',
            'ordered_scratch(1, 0); ptr::drop_in_place(storage.cast::<Input>());')
    replace(root / 'codec.rs', 'out.resize(size, 0);',
            'super::wire::ordered_scratch(2, size); out.resize(size, 0);')
    with wire.open('a') as f:
        f.write('\nunsafe extern "C" { pub(super) safe fn ordered_scratch(phase: u32, n: usize); }\n')
