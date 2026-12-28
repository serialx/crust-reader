"""Run the shipping list recorder with scripted glyph admissions and a panel witness."""
from pathlib import Path
import subprocess
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
SOURCE = HERE.parents[2] / 'rust/crates/xp-ffi/src/app/scene/list/record.rs'


def main():
    source = SOURCE.read_text()
    # Include the real table mask and loop. Start at fn to ignore its visibility.
    start = source.index('fn menu_tables(')
    end = source.index('/// How a popup shares', start)
    with TemporaryDirectory() as folder:
        work = Path(folder)
        (work / 'record.rs').write_text(source[start:end])
        (work / 'probe.rs').write_bytes((HERE / 'probe.rs').read_bytes())
        subprocess.run(['rustc', '--edition=2021', '--test', '--cfg', 'feature="sd-font-catalog"',
                        'probe.rs', '-o', 'probe'], cwd=work, check=True)
        subprocess.run([work / 'probe'], check=True)


if __name__ == '__main__':
    main()
