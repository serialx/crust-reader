"""Run the shell's download start on a host without the device bindings."""
from pathlib import Path
import subprocess
import tempfile

HERE = Path(__file__).resolve().parent


def run(out):
    shell = (HERE.parents[1] / 'rust/crates/xp-ffi/src/app/catalog/shell.rs').read_text()
    start = shell.index('    pub(in crate::app) fn begin_download(')
    end = shell.index('\n    }', start) + len('\n    }')
    (out / 'begin_download.rs').write_text('impl Shell {\n' + shell[start:end] + '\n}\n')
    test = out / 'download_order.rs'
    test.write_bytes((HERE / test.name).read_bytes())
    subprocess.run(['rustc', '--edition=2021', '--test', test, '-o', out / 'order'], check=True)
    subprocess.run([out / 'order'], check=True)


if __name__ == '__main__':
    with tempfile.TemporaryDirectory() as tmp:
        run(Path(tmp))
