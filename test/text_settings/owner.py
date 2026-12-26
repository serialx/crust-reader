"""Link the reader's actual owner to the app-test settings store and fake hardware."""
from pathlib import Path
import subprocess
import sys

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def build(out, mutation=''):
    def write(path, data):
        path.parent.mkdir(parents=True, exist_ok=True)
        if path.is_symlink():
            path.unlink()
        if not path.exists() or path.read_text() != data:
            path.write_text(data)

    def link(path):
        target = out / path
        target.parent.mkdir(parents=True, exist_ok=True)
        if not target.exists():
            target.symlink_to(ROOT / path)

    ffi = Path('rust/crates/xp-ffi')
    for item in ['scripts', 'src', 'lib', 'test', 'rust/test', 'rust/vendor', 'rust/Cargo.toml', 'rust/Cargo.lock',
                 ffi/'Cargo.toml', ffi/'build.rs', ffi/'include']:
        link(item)
    for crate in (ROOT/'rust/crates').iterdir():
        if crate.name != 'xp-ffi':
            link(crate.relative_to(ROOT))
    children = ffi/'src/app/epub/children'
    for path in (ROOT/ffi/'src').rglob('*.rs'):
        name = path.relative_to(ROOT)
        source = path.read_text()
        if name == ffi/'src/app/mod.rs':
            source = source.replace('#[cfg(test)]\nmod test_resources;', 'mod test_resources;')
        elif name == ffi/'src/app/home_books.rs':
            source = source.replace('#[cfg(test)]\npub(super) mod tests', 'pub(super) mod tests')
            source = source.replace('use alloc::{boxed::Box, vec};', '#[cfg(test)] use alloc::{boxed::Box, vec};')
        elif name == children/'mod.rs':
            source = source.replace('#[cfg(not(feature = "app-test"))]\npub(in crate::app) mod text;', 'mod text;')
        elif name == children/'text.rs':
            source = source[:source.index('fn app()')] + (HERE/'leaves.rs').read_text() + source[source.index('#[repr(u8)]'):]
            source = source.replace('(app().resources.language)()', '0').replace('(services.language)()', '0')
            source = source.replace('app::request_update()', 'update()')
            source = source.replace('crate::font_sd::catalog::', 'fixture_fonts::')
            source = source.replace('feature = "vector-fonts"', 'feature = "app-test"')
            if mutation == '--without-input-gate':
                source = source.replace('if m.gate.needs_input()', 'if false')
        elif name == children/'text/view.rs':
            source = source.replace('use crate::app::{epub::option_popup::text_settings, scene};', '')
            source = source.replace('feature = "vector-fonts"', 'feature = "app-test"')
            source = source.replace('scene::paint(', 'paint_frame(')
            source = source.replace('app::header::reader(', 'draw_header(')
            if mutation == '--without-retry':
                source = source.replace('!(*f).commands.recover(services)', '(*f).commands.as_slice().is_empty()')
        else:
            link(name)
            continue
        write(out/name, source)

    subprocess.run(['cargo', 'build', '--offline', '--locked', '--release', '-p', 'xp-ffi',
                    '--manifest-path', out/'rust/Cargo.toml', '--target-dir', out/'target',
                    '--features', 'app-test,sd-font-catalog'], cwd=ROOT/'rust', check=True)
    return out/'target/release/libxp_ffi.a'


if __name__ == '__main__':
    build(Path(sys.argv[1]).resolve())
