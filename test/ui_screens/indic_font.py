#!/usr/bin/env python3
"""Regenerate fonts/IndicTest_14.cpfont.gz and fonts/IndicNested_14.cpfont.gz, the card fonts of the `indic-*` screen groups.

    pip install fonttools uharfbuzz freetype-py
    python3 test/ui_screens/indic_font.py <dir with NotoSans<Script>-Regular.ttf>

Each style of IndicTest holds another script, so one small file shapes four of them. Its tables are at
most 16 KB for each style, so they also fit the heap of a C3 board. IndicNested has one style, Telugu,
whose lookups start each other two levels deep. A subset keeps the letters of its book in fixtures.py
and each glyph that HarfBuzz uses while it shapes that text.

Noto Sans Devanagari, Malayalam, Tamil, Sinhala and Telugu: https://github.com/notofonts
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

from fixtures import (HEAP_TABLES, INDIC_FONT, INDIC_LANGUAGE, NESTED_FONT, indic_text, nested_text,
                      shaping_sections)

CONVERTER = Path(__file__).resolve().parents[2] / 'lib/EpdFont/scripts'
sys.path.insert(0, str(CONVERTER))
from shaping_blob import SCRIPTS  # noqa: E402

# The converter's option for each style, its tags in the book, its script and that script's ISO tag.
STYLES = [('regular', '', 'devanagari', 'Deva'), ('bold', 'b', 'malayalam', 'Mlym'),
          ('italic', 'i', 'tamil', 'Taml'), ('bolditalic', 'b i', 'sinhala', 'Sinh')]
FONTS = [(INDIC_FONT, 'IndicTest', [(option, indic_text(tags), script, tag) for option, tags, script, tag in STYLES]),
         (NESTED_FONT, 'IndicNested', [('regular', nested_text(), 'telugu', 'Telu')])]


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


def make(fonts, target, family, styles):
    command = [sys.executable, str(CONVERTER / 'fontconvert_sdcard.py'), '--size', '14', '--name', family,
               '--intervals', ','.join(['ascii', 'punctuation', *(script for _, _, script, _ in styles)])]
    with tempfile.TemporaryDirectory() as folder:
        for option, text, script, tag in styles:
            path = Path(folder) / f'{option}.ttf'
            tight(fonts / f'NotoSans{script.capitalize()}-Regular.ttf', path, text, script, tag)
            command += ['--' + option, str(path)]
        output = Path(folder) / 'font.cpfont'
        subprocess.run([*command, '-o', str(output)], check=True)
        data = output.read_bytes()
    sizes = [size for _, _, size in shaping_sections(data)]
    if len(sizes) != len(styles) or max(sizes) > HEAP_TABLES:
        sys.exit(f'shaping tables of {sizes} bytes: each style needs one of at most {HEAP_TABLES}')
    target.write_bytes(gzip.compress(data, mtime=0))
    print(f'{target.name}: {target.stat().st_size} bytes, shaping tables {sizes}')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('fonts', type=Path)
    fonts = parser.parse_args().fonts
    for target, family, styles in FONTS:
        make(fonts, target, family, styles)


if __name__ == '__main__':
    main()
