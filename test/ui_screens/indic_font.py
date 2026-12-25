#!/usr/bin/env python3
"""Regenerate the card fonts of the `indic-*` screen groups: IndicTest, IndicNested and IndicDeep in fonts/.

    pip install fonttools uharfbuzz freetype-py
    python3 test/ui_screens/indic_font.py <dir with NotoSans<Script>-Regular.ttf>

Each style of IndicTest holds another script, so one small file shapes four of them. Its tables are at
most 16 KB for each style, so they also fit the heap of a C3 board. IndicNested has one style, Telugu,
whose lookups start each other two levels deep. IndicDeep is the same font with more lookups between
them, up to the eight levels that CrossPoint allows. A subset keeps the letters of its book in fixtures.py
and each glyph that HarfBuzz uses while it shapes that text.

Noto Sans Devanagari, Malayalam, Tamil, Sinhala and Telugu: https://github.com/notofonts
(SIL OFL 1.1, see fonts/OFL.txt).
"""
import argparse
import copy
import gzip
import itertools
import subprocess
import sys
import tempfile
from pathlib import Path

import uharfbuzz as hb
from fontTools import subset
from fontTools.ttLib import TTFont
from fontTools.ttLib.tables import otTables

from fixtures import (DEEP_FONT, HEAP_TABLES, INDIC_FONT, INDIC_LANGUAGE, NESTED_FONT, indic_text, nested_text,
                      shaping_sections)

CONVERTER = Path(__file__).resolve().parents[2] / 'lib/EpdFont/scripts'
sys.path.insert(0, str(CONVERTER))
from shaping_blob import SCRIPTS  # noqa: E402

# The converter's option for each style, its tags in the book, its script and that script's ISO tag.
STYLES = [('regular', '', 'devanagari', 'Deva'), ('bold', 'b', 'malayalam', 'Mlym'),
          ('italic', 'i', 'tamil', 'Taml'), ('bolditalic', 'b i', 'sinhala', 'Sinh')]
FONTS = [(INDIC_FONT, 'IndicTest', [(option, indic_text(tags), script, tag) for option, tags, script, tag in STYLES]),
         (NESTED_FONT, 'IndicNested', [('regular', nested_text(), 'telugu', 'Telu')]),
         (DEEP_FONT, 'IndicDeep', [('regular', nested_text(), 'telugu', 'Telu')])]
LEVELS = 8  # MAX_NESTING_LEVEL in rust/crates/xp-shape/src/buffer.rs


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


def deepen(path):
    """Put lookups that only start the next one before each nested lookup, until LEVELS are used."""
    font = TTFont(path, recalcTimestamp=False)
    for tag, context, action in (('GSUB', 6, 'Subst'), ('GPOS', 8, 'Pos')):
        table = font[tag].table
        lookups = table.LookupList.Lookup

        def started(value):
            """The lookups that a rule in this part of the table starts."""
            if type(value).__name__ == action + 'LookupRecord':
                return {value.LookupListIndex}
            parts = value if isinstance(value, list) else vars(value).values() if hasattr(value, '__dict__') else ()
            return set().union(*map(started, parts))

        def depth(index):
            return max((1 + depth(child) for child in started(lookups[index].SubTable)), default=0)

        roots = {index for record in table.FeatureList.FeatureRecord for index in record.Feature.LookupListIndex}
        for index in set().union(*(started(lookups[root].SubTable) for root in roots)) - roots:
            for _ in range(LEVELS - 1 - depth(index)):
                moved = lookups[index]
                step = getattr(otTables, 'ChainContext' + action)()
                step.Format = 3
                step.BacktrackCoverage, step.LookAheadCoverage = [], []
                step.BacktrackGlyphCount = step.LookAheadGlyphCount = 0
                every = otTables.Coverage()
                every.glyphs = font.getGlyphOrder()[:]
                record = getattr(otTables, action + 'LookupRecord')()
                record.SequenceIndex, record.LookupListIndex = 0, len(lookups)
                step.InputCoverage, step.InputGlyphCount = [every], 1
                setattr(step, action + 'LookupRecord', [record])
                setattr(step, action + 'Count', 1)
                lookups[index] = copy.copy(moved)
                lookups[index].LookupType, lookups[index].SubTable, lookups[index].SubTableCount = context, [step], 1
                lookups.append(moved)
        table.LookupList.LookupCount = len(lookups)
        if max(map(depth, roots)) != LEVELS:
            sys.exit(f'{tag}: the lookups do not nest {LEVELS} levels')
    font.save(path)


def make(fonts, target, family, styles):
    command = [sys.executable, str(CONVERTER / 'fontconvert_sdcard.py'), '--size', '14', '--name', family,
               '--intervals', ','.join(['ascii', 'punctuation', *(script for _, _, script, _ in styles)])]
    with tempfile.TemporaryDirectory() as folder:
        for option, text, script, tag in styles:
            path = Path(folder) / f'{option}.ttf'
            tight(fonts / f'NotoSans{script.capitalize()}-Regular.ttf', path, text, script, tag)
            if target == DEEP_FONT:
                deepen(path)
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
