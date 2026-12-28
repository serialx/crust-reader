"""X3 panel v1. One row per closed CS, including empty intervals."""
import hashlib
import json
from pathlib import Path
import re
import subprocess
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / 'ui_screens'))
import capture
import guard_pair


def transaction(tagged):
    if len(tagged) % 2 or not set(tagged[::2]) <= {0, 1}:
        raise ValueError('invalid D/C stream')
    commands = bytes(v for dc, v in zip(tagged[::2], tagged[1::2]) if not dc)
    return f'{commands.hex() or "-"} {len(tagged) // 2} {hashlib.sha256(tagged).hexdigest()}'


def host_rows(data):
    while data:
        size = int.from_bytes(data[:4], 'little')
        if len(data) < 4 + size:
            raise ValueError('short bus transaction')
        yield transaction(data[4:4 + size])
        data = data[4 + size:]


def requests(case):
    for row in capture.refresh_rows(capture.records(case / 'run/console.jsonl')):
        line = row['line']
        if match := re.search(r'\[EPD\] displayBuffer mode=(\d+)', line):
            yield ('full', 'half', 'fast')[int(match[1])]
        elif '[EPD] displayGrayBuffer' in line:
            yield 'grayscale'
        elif '[EPD] displayWindow' in line:
            yield 'window'


def form(rows, kinds):
    count = sum(bytes.fromhex(r.split()[0]).count(0x12) for r in rows if not r.startswith(('-', 'RESET')))
    return dict(cs=rows, requests=list(kinds), refreshes=count)


def decode(case):
    rows, _, _ = guard_pair.wire(case / 'wire')
    return form(rows, requests(case))


def proof(executable, case):
    from PIL import Image
    if (case / 'panel.json').is_file():
        actual = json.loads((case / 'panel.json').read_bytes())
        picture = case / 'shots/boot.png'
    else:
        actual = decode(case)
        picture = case / 'run/shots/boot.png'
    with Image.open(picture) as image:
        # Undo portrait presentation. Bus::plane reverses native row order.
        frame = image.transpose(Image.Transpose.ROTATE_90).convert('1', dither=0).tobytes()
    data = subprocess.check_output([executable], input=frame)
    host = form(list(host_rows(data)), ['fast'])
    # QEMU reset and two empty GPIO setup intervals precede Panel::begin.
    rows = actual['cs']
    if rows[:3] != ['RESET', transaction(b''), transaction(b'')]:
        raise ValueError('unexpected GPIO startup')
    # First OP_DISPLAY ends after the second refresh and old-plane sync.
    stop = [i for i, r in enumerate(rows) if r.startswith('12 ')][1] + 4
    guest = form(rows[3:stop], actual['requests'][:1])
    if host != guest:
        for i, (a, b) in enumerate(zip(host['cs'], guest['cs'])):
            if a != b:
                raise ValueError(f'panel transaction {i}: host {a}, emulator {b}')
        raise ValueError('panel length or refresh mismatch')
    print(len(host['cs']), 'CS,', host['requests'], host['refreshes'], 'refreshes, SHA256',
          hashlib.sha256(json.dumps(host, sort_keys=True).encode()).hexdigest())


if __name__ == '__main__':
    proof(sys.argv[1], Path(sys.argv[2]))
