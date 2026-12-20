"""Bind retired transfer cases to named frozen inputs."""
from pathlib import Path
import sys

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / 'reader_children'))
from oracle_sources import native_text

out = Path(sys.argv[1])
owner = (HERE.parent / 'ui_runtime/native_oracle/OwnedLegacyActivity.h.txt').read_text()
text = '#pragma once\n#include <Memory.h>\n#include "activities/Activity.h"\n'
text += owner[owner.index('struct OwnedLegacyActivity {'):]
text += '#include "activities/reader/RustEpubPage.h"\n#include "' + str(HERE.parent / 'reader_children/selection_legacy_wire.h') + '"\n'
for name in ('ClipSelectionActivity', 'EpubReaderFootnoteSelectActivity', 'DictionaryWordSelectActivity'):
    text += native_text('src/activities/reader/' + name + '.h') + '\n'
source = native_text('src/activities/reader/RustEpubPage.h')
text += '\nnamespace frozenSelectionTransfer {\n'
text += source[source.index('inline std::unique_ptr<Page> facade('):source.index('inline void paint(')]
text += '\n}\n'
(out / 'FrozenSelectionTransfer.h').write_text(text)
