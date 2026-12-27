"""Link the actual reader save in the disposable store host, including its shipping file guard."""
from pathlib import Path

from trace_hooks import replace

HERE = Path(__file__).parent


def install(base):
    rust = base / 'rust/crates/xp-ffi/src'
    wire = rust / 'settings/wire.rs'
    replace(wire, 'out.close(0);', 'ordered_state_finish(); out.close(0);')
    with wire.open('a') as f:
        f.write('\nunsafe extern "C" { safe fn ordered_state_finish(); }\n')

    stores = (rust / 'app/epub/stores.rs').read_text()
    body = stores[stores.index('pub(super) fn save_state('):stores.index('pub(super) unsafe fn add(')]
    with (rust / 'lib.rs').open('a') as f:
        f.write('\nmod reader_oracle {\n' + (HERE / 'state_reader.rs').read_text() + body + '}\n')
