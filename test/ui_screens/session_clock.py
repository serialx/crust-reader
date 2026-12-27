"""Verify the single page turn in the X3 binary-sync and reader-service guards."""
import json
import re
import subprocess

from picture_recovery import tool

RTC = 1767258000  # --rtc 2026-01-01T09:00:00


def session_trace_args(build):
    """Observe only entry to SessionAccounting::render, without pausing the guest."""
    symbols = subprocess.check_output([tool('nm'), '-C', '--defined-only', build / 'firmware.elf'], text=True)
    name = '<xp_ui::reader::session::SessionAccounting>::render'
    matches = re.findall(r'^([0-9a-f]+) [tT] ' + re.escape(name) + '$', symbols, re.M)
    if len(matches) != 1:
        raise ValueError(f'Expected one {name}, found {len(matches)}')
    return ['--qemu-arg=-trace', '--qemu-arg=i2c_recv', '--qemu-arg=-d', '--qemu-arg=cpu',
            '--qemu-arg=-dfilter', f'--qemu-arg=0x{matches[0]}+1']


def mask(text, field, value):
    # Substitute a complete scalar in place. Re-encoding JSON would hide whitespace and order.
    prefix = f'"{field}":'
    token = prefix + json.dumps(value)
    if text.count(prefix) != 1 or text.count(token) != 1:
        raise ValueError('Expected one canonical ' + field)
    return text.replace(token, prefix + 'null')


def render_clock(trace):
    """X3 reads DS3231 status, then seven BCD registers (Rtc.cpp). Skip boot setup."""
    values = []
    for line in trace.partition('uc8279_refresh ')[2].splitlines():
        if 'i2c_recv recv(addr:0x68)' in line:
            values.append(line.split('data:0x')[1])
    if len(values) != 16:
        raise ValueError('Expected a clock read for each of two renders')
    for offset in (0, 8):
        status, second, minute, hour, day, date, month, year = values[offset:offset + 8]
        if (status, hour, day, date, month, year) != ('00', '09', '04', '01', '01', '26') or not all(
                re.fullmatch('[0-5][0-9]', part) for part in (minute, second)):
            raise ValueError('Unexpected X3 render clock')
        yield int(minute) * 60 + int(second)


def session_bytes(raw, trace, renders):
    """Keep every byte except the two independently checked integer times."""
    # On RV32 the render arguments are self (a0), millis (a1), epoch (a2:a3)
    # and progress (a4). Both SD writes can finish after the page log. Take
    # the two actual samples, including a write that crosses a second.
    samples = re.findall(r'x11/a1\s+([0-9a-f]{8})\s+x12/a2\s+([0-9a-f]{8})\s+x13/a3\s+([0-9a-f]{8})', trace)
    if len(samples) != 2 or len(renders) != 2:
        raise ValueError('Expected two session renders')
    times = []
    for sample, reading, render in zip(samples, render_clock(trace), renders, strict=True):
        millis, low, high = (int(value, 16) for value in sample)
        epoch = high << 32 | low
        if epoch != RTC + reading or abs(reading - render['guest_ms'] // 1000) > 1:
            raise ValueError('RTC and render time disagree')
        if not render['fw_ms'] <= millis < render['fw_ms'] + 1000:
            raise ValueError('Session sample outside the page render')
        times.append((millis, epoch))
    (begin, start), (finish, end) = times
    seconds = (finish - begin) // 1000
    if seconds < 10 or end - start not in (seconds, seconds + 1):
        raise ValueError('Invalid reading interval')
    text = raw.decode()
    record = json.loads(text)
    for key, expected in (('start', start), ('secs', seconds)):
        if type(record[key]) is not int or record[key] != expected:
            raise ValueError(f'Session {key} {record[key]!r} differs from render {expected}')
        text = mask(text, key, expected)
    return text.encode()
