"""Run in RISC-V GDB against a paused X3 or X4 ui_oracle guest only.

Open test/reader_protection's protected.epub, then dismiss its dialog. Source
this file on entry to option_popup::white::present, after flash is mapped.
Leave the guest running after the check. No firmware instrumentation required.
"""

import gdb


def reg(name):
    return int(gdb.parse_and_eval('$' + name)) & 0xffffffff


def write(name, value):
    gdb.execute(f'set ${name} = {value:#x}', to_string=True)


def stop_at(address):
    gdb.execute(f'thbreak *{address:#x}', to_string=True)
    gdb.execute('continue', to_string=True)
    assert reg('pc') == address


def call(address, *args):
    # Use the guest's own RV32 calling convention. A hardware breakpoint at
    # the interrupted PC leaves flash unchanged. Preserve caller-saved regs.
    names = ['ra', 'pc'] + [f'a{i}' for i in range(8)] + [f't{i}' for i in range(7)]
    saved = {name: reg(name) for name in names}
    for i, arg in enumerate(args):
        write(f'a{i}', arg)
    write('ra', saved['pc'])
    write('pc', address)
    stop_at(saved['pc'])
    result = reg('a0')
    for name, value in saved.items():
        write(name, value)
    return result


def read(address, n):
    return bytes(gdb.selected_inferior().read_memory(address, n))


def word(address):
    return int.from_bytes(read(address, 4), 'little')


def check():
    # XP_EPUB_OPTIONS.commit receives the current widget and its replay.
    gdb.execute('set language c++')
    stop_at(int(gdb.parse_and_eval('XP_EPUB_OPTIONS.commit')))
    widget, replay = reg('a0'), reg('a3')
    # Let the rendering owner finish the transfer and drop its frame.
    # Stop on entry to the reader's popup_close while labels are still live.
    close = gdb.parse_and_eval("'rustEpubResources(GfxRenderer&, MappedInputManager&)::leaves'.popup_close")
    stop_at(int(close))
    assert reg('a0') == widget
    # An empty DetachedRows has two false flags and two null pointers.
    sp = reg('sp')
    write('sp', sp - 16)
    out = sp - 16
    gdb.selected_inferior().write_memory(out, bytes(12))
    assert call(replay, widget, 0, 0, out, 1) == 1
    owner, ops = word(out + 4), word(out + 8)
    write('sp', sp)
    assert owner and ops
    band, release, prepare, retire = [word(ops + 4 * i) for i in range(4)]
    assert prepare and retire
    width = int(gdb.parse_and_eval('::renderer.panelWidth'))
    assert width in (792, 800)
    height = 528 if width == 792 else 480

    def pixels():
        data = bytearray()
        for y in range(0, height, 80):
            count = min(height - y, 80)
            buf = call(band, owner, y, count)
            assert buf
            data.extend(read(buf, count * width // 8))
        assert min(data) < 255
        return data

    expected = pixels()
    call(retire, owner)
    stop_at(reg('ra'))  # popup_close has forgotten and deleted the widget.
    for _ in range(2):
        assert call(prepare, owner) == 1
        assert pixels() == expected
        call(retire, owner)
    call(release, owner)
    print(f'Detached white replay passed twice after widget destruction ({len(expected)} bytes)')


check()
