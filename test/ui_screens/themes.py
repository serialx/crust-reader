"""C3 theme variants and read-only QEMU observations of the installed metrics."""
import re
import subprocess
import tempfile
from pathlib import Path


def variants(suite, themes=None):
    """The normal matrix has a small cross-family sample. Explicit values expand any group."""
    sample = suite['theme_matrix']
    for group in suite['groups']:
        name = group['id']
        # Storage.begin fails before settings load (main.cpp).
        if group.get('fault') == 'sd-error':
            yield group
            continue
        if themes is None:
            yield group
        for value in sample.get(name, []) if themes is None else themes:
            if name == 'theme-picker' and value == 4:
                continue  # Four entries on C3.
            yield dict(group, theme=value, settings={**group.get('settings', {}), 'uiTheme': value})


def initial(group):
    if 'theme' in group:
        return group['theme']
    if group['id'].startswith('home-theme-'):
        value = group['settings']['uiTheme']
        return 1 if value == 4 else value  # The C3 enum loader rejects 4.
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
        if sid == 'transfer-wifi' and stored == 4:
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
