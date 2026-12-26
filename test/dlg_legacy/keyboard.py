"""Compare the field metrics and all keyboard label IDs with the old snapshot."""
from contextlib import chdir
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
sys.path.insert(0, str(ROOT / 'test'))
from rust_host import generated_i18n_directory, rust_archive

old = (HERE / 'KeyboardEntryActivity.cpp').read_text()
fields = old[old.index('  if (SETTINGS.uiTheme'):old.index('  out.centered')]
labels = old[old.index('  const StrId ids'):old.index('  return out;')]
with chdir(ROOT / 'rust'):
    archive = Path(rust_archive()).resolve()
with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    source = work / 'test.cpp'
    source.write_text('''
#include <I18nKeys.h>
#include <cstdio>
#include <iterator>
struct CrossPointSettings { enum {ROUNDEDRAFF = 1}; int uiTheme; } SETTINGS;
int main() {
  for (int i = 0; i < 64; ++i) {
    SETTINGS.uiTheme = i % 2;
    struct { int field_normal, field_cursor, field_end; uint16_t strings[18]; } out{i,i+1,-i};
''' + fields + labels + '''
    printf("%d %d %d", out.field_normal, out.field_cursor, out.field_end);
    for (auto id : out.strings) printf(" %u", unsigned(id));
    puts("");
  }
}
''')
    subprocess.run(['c++', '-std=c++20', '-I', generated_i18n_directory(archive),
                    source, '-o', work / 'legacy'], check=True)
    expected = subprocess.check_output([work / 'legacy'])
    deps = archive.parent / 'deps'
    library = max(deps.glob('libxp_ui-*.rlib'), key=lambda p: p.stat().st_mtime)
    subprocess.run(['rustc', '--edition=2021', '-Cpanic=abort', '-Clto=fat', '-Copt-level=1', HERE / 'keyboard.rs',
                    '--extern', f'xp_ui={library}', '-L', f'dependency={deps}', '-o', work / 'policy'], cwd=ROOT / 'rust', check=True)
    actual = subprocess.check_output([work / 'policy'])
    assert actual == expected
    assert subprocess.check_output([work / 'policy', 'fault']) != expected
    print('64 keyboard field and label snapshots matched')
