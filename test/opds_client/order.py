"""Run the shell's download and Details starts without the device bindings."""
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent


def method(text, name):
    start = text.rindex('\n', 0, text.index('fn ' + name + '('))
    return text[start:text.index('\n    }', start) + len('\n    }')]


def opening(shell, catalog):
    details = (catalog / 'opds/details.rs').read_text()
    opds = (catalog / 'opds.rs').read_text()
    # Keep the real fetch decision, loading call, error branch and releases.
    body = method(details, 'open_details')
    have_self = body[body.index('        let have_self'):body.index('        let target')]
    begin = body.index('        let copied =')
    end = body.index('\n', body.index('shell.release_font_caches();'))
    assert end < body.index('shell.push(owner)')
    assert 'Some(true) => self.start(shell)' in method(details, 'details_returned')
    start = method(opds, 'start').replace('Shell<Self>', 'Shell')
    methods = ''.join(method(shell, name) for name in ('prepare_loading', 'begin_loading', 'begin_details'))
    return ('impl Shell {' + methods + '\n}\nimpl Opds {\n'
            '    fn open(&self, shell: &Shell, book: Book) {\n' + have_self + body[begin:end] +
            '\n        shell.push();\n    }\n' + start + '\n}\n')


def run(out):
    catalog = HERE.parents[1] / 'rust/crates/xp-ffi/src/app/catalog'
    shell = (catalog / 'shell.rs').read_text()
    (out / 'opening.rs').write_text(opening(shell, catalog))
    (out / 'begin_download.rs').write_text('impl Shell {' + method(shell, 'begin_download') + '\n}\n')
    for name in ('opening', 'download'):
        test = out / (name + '_order.rs')
        test.write_bytes((HERE / test.name).read_bytes())
        subprocess.run(['rustc', '--edition=2021', '--test', test, '-o', out / name], check=True)
        subprocess.run([out / name, '--nocapture', '--test-threads=1'], check=True)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
