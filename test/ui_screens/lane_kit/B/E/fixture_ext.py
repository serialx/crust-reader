"""SD open and decoder allocation failures in the disposable C3 emulator only."""
from pathlib import Path
import os,sys,subprocess,re


def sleep_symbol(symbols, name):
    """The public overlay entry can disappear when sleep calls draw directly."""
    names = (name, 'xp_ffi::png::overlay::draw') if name == 'xp_png_overlay' else (name,)
    for candidate in names:
        matches = re.findall(r'^([0-9a-f]+) [Tt] ' + re.escape(candidate) + r'$', symbols, re.M)
        if len(matches) == 1:
            return '0x' + matches[0]
        if matches:
            raise ValueError(f'Expected one {candidate} symbol, found {len(matches)}')
    raise ValueError('Missing sleep breakpoint symbol: ' + ' or '.join(names))


def extend(suite):
    from copy import deepcopy
    groups={g['id']:g for g in suite['groups']}
    for name,old in [('sd','sleep-custom-image'),('oom','sl3-alpha')]:
        g=deepcopy(groups[old])
        g['id']=g['screens'][0]['id']='sl3-'+name
        g['fault']=g['id']
        g['screens'][0]['steps']=['heap:entry','wait-log:Auto-sleep triggered']
        g['settings'].update(sleepTimeoutMinutes=1,quickResumeSleepScreen=0)
        suite['groups'].append(g)
    for name,g in groups.items():
        if not name.startswith(('sleep-', 'sl3-')) or g['fixture']=='empty':continue
        groups[name]['fault']='sl3-clock'
    # Use the project's existing socket lifecycle, deadlines and cleanup.
    import fault
    script=Path(fault.__file__).read_text()
    script=script.replace("if grid or fault != 'wifi-scan':","if grid or fault not in ('wifi-scan','sl3-oom','sl3-sd'):")
    anchor="        elif fault == 'wifi-scan':"
    additions="""        elif fault in ('sl3-sd', 'sl3-oom'):
            script = case / (fault + '.gdb')
            from fixture_ext import sleep_symbol
            symbols = subprocess.check_output(['riscv32-esp-elf-nm','-nC',str(build / 'firmware.elf')], text=True)
            def symbol(name):
                return sleep_symbol(symbols, name)
            def stop(name):
                return 'thbreak *'+symbol(name)+'\\ncontinue\\n'
            before_attach = f'''python
import time
with open({str(stdout.name)!r}, 'rb') as events:
    while b'heap:entry' not in events.read():
        time.sleep(0.005)
        events.seek(0)
time.sleep(0.05)
end
'''
            commands = stop('sl3_exit')
            if fault == 'sl3-sd':
                commands += stop('HalStorage::openFileForRead(char const*, char const*, HalFile&)')
                commands += 'x/s $a2\\n'
            else:
                commands += stop("xp_png_overlay") + "thbreak *"+symbol("heap_caps_malloc")+" if $a0 > 8192\\ncontinue\\n"
                commands += 'p/d $a0\\n'
            commands += 'bt 14\\nset $a0 = 0\\nset $pc = $ra\\necho SL3 injected\\ndetach\\nquit'
"""
    additions += """        elif fault == 'sl3-clock':
            script = case / 'date.gdb'
            commands = 'detach\\nquit'
"""
    # At this point the empty-card fixture has been staged and -S has
    # stopped the virtual CPU before reset.
    sign = "                with (case / 'gdb.log').open('w') as log:"
    assert script.count(sign)==1
    script=script.replace(sign, """                if fault == 'sl3-clock':
                    from fixture_ext import freeze_mtime
                    freeze_mtime(case/'run/card.img')
"""+sign)
    assert script.count(anchor)==1
    exec(compile(script.replace(anchor, additions+anchor),fault.__file__,'exec'),fault.__dict__)

def final_files(case):
    from fat35 import files35
    for path,data,_ in sorted(files35(case)):
        if path.lower().startswith('/.crosspoint/') and path.lower().endswith(('.bmp','/state.json','/sleep_frame.bin','/book.bin')):yield path,data

def seed(case,kind,assets):
    import os
    for path,_ in assets:
        for child in (path.rglob('*') if path.is_dir() else [path]):
            os.utime(child,(1704067200,1704067200))
    if 'SL3_SEED' in os.environ and kind in ('sleep-custom','sl3-epub','sl3-txt','xtc'):
        global active_case
        if case.name.startswith(('x3-','x4-')):
            active_case=case.name
        root=Path(os.environ['SL3_SEED'])/active_case
        d=case/'assets'/'repeat'
        for file in sorted(root.rglob('*.bmp')):
            child=d/file.relative_to(root)
            child.parent.mkdir(exist_ok=True,parents=True)
            child.write_bytes(file.read_bytes())
        assert d.exists()
        for p in sorted(d.iterdir()): assets.append((p,'/.crosspoint'))
    return assets

def freeze_mtime(card):
    # The CLI sets FAT modification time to the host clock at --put.
    # A cache hit requires an identical source path, file length and time.
    assert card.name=='card.img' and card.parent.name=='run'
    with card.open('r+b') as f:
        def read(at,n):
            f.seek(at)
            return f.read(n)
        def value(at,n):
            return int.from_bytes(read(at,n),'little')
        boot=value(454,4)*512
        assert value(boot+11,2)==512 and read(boot+82,5)==b'FAT32'
        block=value(boot+13,1)*512
        fat=boot+value(boot+14,2)*512
        start=fat+value(boot+36,4)*512*value(boot+16,1)
        def visit(cluster):
            while 2<=cluster<0xffffff8:
                offset=start+(cluster-2)*block
                for at in range(offset,offset+block,32):
                    e=read(at,32)
                    if not e[0]:return
                    if e[0] in (46,229) or e[11]&8:continue
                    stamp=bytes.fromhex('00002158')
                    f.seek(at+13)
                    f.write(bytes([0])+stamp+stamp[2:])
                    f.seek(at+22)
                    f.write(stamp)
                    if e[11]&16:visit(value(at+20,2)*65536+value(at+26,2))
                cluster=value(fat+cluster*4,4)&0xfffffff
        visit(value(boot+44,4))
