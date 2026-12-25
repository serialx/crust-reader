#!/usr/bin/env python3
"""Regenerate fonts/IndicTest_14.cpfont.gz, the card font of the `indic-*` screen groups.

    pip install fonttools uharfbuzz freetype-py
    python3 test/ui_screens/indic_font.py <dir with NotoSans<Script>-Regular.ttf>

Each style of the family holds another script, so one small file shapes four of them. A C3 board
only shapes with tables of up to 16 KB for each style. The subset keeps the letters of the book in
fixtures.py and each glyph that HarfBuzz uses while it shapes that text.

Noto Sans Devanagari, Malayalam, Tamil and Sinhala: https://github.com/notofonts
(SIL OFL 1.1, see fonts/OFL.txt).
"""
import argparse
import gzip
import itertools
import subprocess
import sys
import tempfile
from pathlib import Path

import uharfbuzz as hb
from fontTools import subset
from fontTools.ttLib import TTFont

from fixtures import HEAP_TABLES, INDIC_FONT, INDIC_LANGUAGE, indic_text, shaping_sections

CONVERTER = Path(__file__).resolve().parents[2] / 'lib/EpdFont/scripts'
sys.path.insert(0, str(CONVERTER))
from shaping_blob import SCRIPTS  # noqa: E402

# The converter's option for each style, its tags in the book, its script and that script's ISO tag.
STYLES = [('regular', '', 'devanagari', 'Deva'), ('bold', 'b', 'malayalam', 'Mlym'),
          ('italic', 'i', 'tamil', 'Taml'), ('bolditalic', 'b i', 'sinhala', 'Sinh')]


def tight(source, output, text, script, tag):
    """Save the font with the letters of `text` and only the ligatures and forms that it uses."""
    font = hb.Font(hb.Face(source.read_bytes()))
    used = set()
    for word, language in itertools.product(text.split(), ['und', INDIC_LANGUAGE]):
        buffer = hb.Buffer()
        buffer.add_str(word)
        buffer.direction, buffer.script, buffer.language = 'ltr', tag, language

        def step(_):
            if buffer.content_type == hb.BufferContentType.GLYPHS:
                used.update(glyph.codepoint for glyph in buffer.glyph_infos)
            return True

        buffer.set_message_func(step)
        hb.shape(font, buffer)
        step(None)
    face = TTFont(source, recalcTimestamp=False)
    names = face.getGlyphOrder()
    options = subset.Options(layout_features=['*'], layout_closure=False, hinting=False, notdef_outline=True,
                             layout_scripts=[*SCRIPTS[script].ot_tags, 'DFLT'])
    cut = subset.Subsetter(options)
    # The dotted circle, the joiners and the letter that tells the converter which script this is.
    cut.populate(unicodes=set(map(ord, text)) | {0x25cc, 0x200c, 0x200d, SCRIPTS[script].probe},
                 glyphs=[names[g] for g in used])
    cut.subset(face)
    face.save(output)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('fonts', type=Path)
    fonts = parser.parse_args().fonts
    command = [sys.executable, str(CONVERTER / 'fontconvert_sdcard.py'), '--size', '14', '--name', 'IndicTest',
               '--intervals', ','.join(['ascii', 'punctuation', *(script for _, _, script, _ in STYLES)])]
    with tempfile.TemporaryDirectory() as folder:
        for option, tags, script, tag in STYLES:
            path = Path(folder) / f'{option}.ttf'
            tight(fonts / f'NotoSans{script.capitalize()}-Regular.ttf', path, indic_text(tags), script, tag)
            command += ['--' + option, str(path)]
        output = Path(folder) / 'IndicTest_14.cpfont'
        subprocess.run([*command, '-o', str(output)], check=True)
        data = output.read_bytes()
    sizes = [size for _, _, size in shaping_sections(data)]
    if len(sizes) != len(STYLES) or max(sizes) > HEAP_TABLES:
        sys.exit(f'shaping tables of {sizes} bytes: each style needs one of at most {HEAP_TABLES}')
    INDIC_FONT.write_bytes(gzip.compress(data, mtime=0))
    print(f'{INDIC_FONT.name}: {INDIC_FONT.stat().st_size} bytes, shaping tables {sizes}')


if __name__ == '__main__':
    main()
