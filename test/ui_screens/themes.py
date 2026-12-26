"""C3 theme variants and read-only QEMU observations of the installed metrics."""
import json
import re
import subprocess
import tempfile
from pathlib import Path


# CrossPointSettings.h: uiTheme = LYRA. A case without uiTheme starts with it.
DEFAULT = 1
# The families that a step expands to every theme.
EXPANDED = """keyboard-layers bookmarks files koreader library-search opds wifi wifi-populated
general display controls reader-settings reader-text library-settings bluetooth clock status-cache
fixture-settings-home-button theme-picker home-theme-0 home-theme-1 home-theme-2 home-theme-3
home-theme-4 fixture-opds-browse fixture-frontlight-mono fixture-frontlight-warm""".split()
# Their plain case can stand for a theme case, so it carries the same theme probes.
OBSERVED = {*EXPANDED, 'broken-book', 'reader', 'sleep-overlay-image',
            'transfer', 'clippings', 'library', 'qr', 'dictionary-pages', 'home-cold-covers',
            'image-navigation', 'xtc', 'xtc-gray', 'reader-status-book', 'reader-status-chapter',
            'reader-status-cjk', 'reader-status-hidden', 'reader-popups', 'popup-bar-only',
            'files-open', 'library-remove', 'image-cover', 'percent', 'percent-keypad'}
# With Grid (4) injected, these send the same bytes and write the same files as with
# Lyra on a C3. Every reader of the raw value treats both alike there. The other
# families show or save the value. test_theme_repeats.py checks the readers.
GRID_AS_LYRA = {'bookmarks', 'broken-book', 'files', 'fixture-opds-browse', 'fixture-settings-home-button',
                'keyboard-layers', 'koreader', 'library-search', 'opds', 'reader', 'reader-settings',
                'reader-text', 'sleep-overlay-image'}


def run_key(group):
    """Everything that the group's run depends on. Only the names of the group and its screens stay out."""
    settings = {'uiTheme': DEFAULT, **group.get('settings', {})}
    grid = group.get('theme') == 4
    if grid and group['id'] in GRID_AS_LYRA:
        settings['uiTheme'], grid = DEFAULT, False
    # A screen name starts with its group's name in the home-theme family.
    screens = [dict(s, id=s['id'].removeprefix(group['id'])) for s in group['screens']]
    rest = {k: v for k, v in group.items() if k not in ('id', 'theme', 'settings', 'screens')}
    return json.dumps([settings, grid, screens, rest], sort_keys=True)


def distinct(groups):
    """Drop each theme case whose run repeats another case. Plain cases always stay."""
    groups = list(groups)
    first = {}
    for group in sorted(groups, key=lambda g: 'theme' in g):
        first.setdefault(run_key(group), group)
    return [g for g in groups if 'theme' not in g or first[run_key(g)] is g]


def variants(suite, themes=None):
    """The normal matrix has a small cross-family sample without repeats.

    Explicit values expand any group and keep every requested case.
    """
    cases = declared(suite, themes)
    return distinct(cases) if themes is None else list(cases)


def declared(suite, themes=None):
    sample = suite['theme_matrix']
    for group in suite['groups']:
        name = group['id']
        # Storage.begin fails before settings load (main.cpp).
        if group.get('fault') == 'sd-error':
            yield group
            continue
        if themes is None:
            yield group
            if name in suite.get('x3_themes', ()):
                # The plain case already exercises its installed style on both boards.
                for value in range(4):
                    if value != initial(group):
                        yield dict(group, machines=['x3'], theme=value,
                                   settings={**group.get('settings', {}), 'uiTheme': value})
        for value in sample.get(name, []) if themes is None else themes:
            if name == 'theme-picker' and value == 4:
                continue  # Four entries on C3.
            yield dict(group, theme=value, settings={**group.get('settings', {}), 'uiTheme': value})


def initial(group):
    if 'theme' in group:
        return group['theme']
    update = group['id'].startswith('fixture-upd-') and group['id'].endswith('-theme2')
    if update or group['id'] in OBSERVED or group['id'].startswith('draw-'):
        value = group.get('settings', {}).get('uiTheme', DEFAULT)
        return DEFAULT if value == 4 else value  # The C3 enum loader rejects 4.
    return None


def case_name(group, machine, orientation, dark):
    suffix = f"-t{group['theme']}" if 'theme' in group else ''
    return f'{machine}-o{orientation}-d{dark}-{group["id"]}{suffix}'


def resolve(build, gdb):
    # Resolve both members from DWARF. Metrics::values are TU-local constexpr
    # objects, so use the linked addresses, not the constant debug values.
    with tempfile.TemporaryDirectory() as tmp:
        symbols = Path(tmp) / 'symbols'
        result = subprocess.run([
            str(gdb), '-nx', '--batch', str(build / 'firmware.elf'),
            '-ex', 'p/x &UITheme::instance.currentMetrics',
            '-ex', 'p/x &((CrossPointSettings*)&_ZZN16PersistableStoreI18CrossPointSettingsE11getInstanceEvE8instance)->uiTheme',
            '-ex', f'maintenance print msymbols {symbols}',
        ], check=True, text=True, capture_output=True)
        metrics, stored = re.findall(r'^\$\d+ = (0x[0-9a-f]+)$', result.stdout, re.M)
        table = symbols.read_text()
    styles = {}
    for kind, name in enumerate(['Base', 'Lyra', 'Lyra3Covers', 'RoundedRaff']):
        address, = re.findall(rf' (0x[0-9a-f]+) .*?\s{name}Metrics::values\s+UITheme\.cpp$', table, re.M)
        styles[address] = kind
    if len(styles) != 4:
        raise ValueError('Ambiguous theme metrics')
    return {'metrics': metrics, 'stored': stored, 'styles': styles}


def instrument(steps, probe):
    for step in steps:
        yield step
        if step.startswith('shot:'):
            yield 'hmp:xp /1bx ' + probe['stored']
            yield 'hmp:xp /1wx ' + probe['metrics']


def observe(rows, probe, group, screens, console):
    """Check every shot against independent expectations, including grid fallback."""
    stored = initial(group)
    shots = {row['name']: i for i, row in enumerate(rows) if row.get('step') == 'shot'}
    previous = -1
    specs = {s['id']: s for s in group['screens']}
    for screen in screens:
        sid = screen['id']
        spec = specs[sid]
        i = shots[sid]
        values = []
        for key, row in zip(('stored', 'metrics'), rows[i + 1:i + 3]):
            address, value = row['output'].split(': ')
            if row['step'] != 'hmp' or int(address, 16) != int(probe[key], 16):
                raise ValueError(f'{sid}: invalid theme probe')
            values.append(int(value, 16))
        raw, pointer = values
        kind = probe['styles'].get(hex(pointer))
        if spec.get('next_theme'):
            stored = (stored + 1) % 4
        # Join Network restarts the C3. The one-time RAM injection is gone on reload.
        if sid in ('transfer-wifi', 'draw-sd-caption-transfer-wifi') and stored == 4:
            stored = 1
        expected = 1 if stored == 4 else stored
        if (raw, kind) != (stored, expected):
            raise ValueError(f'{sid}: expected stored/style {stored}/{expected}, got {raw}/{kind}')
        screen['theme'] = {'stored': raw, 'installed': kind}
        # Keep the install point relative to requests, including off flags
        # and window geometry lost when reducing each request to its kind.
        trace = []
        for row in console:
            if previous < row['t'] <= rows[i]['t']:
                match = re.search(r'\[UI\] Using .* theme$|\[EPD\] display(?:Buffer|GrayBuffer|Window).*', row['line'])
                if match:
                    trace.append(match[0])
        screen['theme_trace'] = trace
        if 'reloads' in spec:
            events = [event for event in trace if event.startswith('[UI]')]
            if len(events) != spec['reloads']:
                raise ValueError(f'{sid}: expected {spec["reloads"]} theme installations, got {len(events)}')
            if sid != 'cold' and len(screen['refresh_requests']) != len(spec['steps']):
                raise ValueError(f'{sid}: expected one refresh per picker press')
        previous = rows[i]['t']
        if 'replay_of' in spec:
            original = rows[shots[spec['replay_of']]]
            if rows[i]['pixels_sha256'] != original['pixels_sha256']:
                raise ValueError(f'{sid}: replay pixels changed')
