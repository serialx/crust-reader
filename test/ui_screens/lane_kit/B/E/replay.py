"""Usage in an instrumented scratch parent checkout: replay.py BUILD EMULATOR_JSON OUT [capture args]."""
import json,sys,time,fcntl,os
from pathlib import Path
root=Path('test/ui_screens').resolve()
sys.path.insert(0,str(root))
import capture,fixtures
suite=json.loads((root/'screens.json').read_text())
suite['theme_matrix']={}
sources={g['id']:g for g in suite['groups']}
suite['groups']=[g for g in sources.values() if not g['id'].startswith('sl3-')]
def add(key,base,mode=6,fixture=None,overrides=None):
    g=sources[base]
    steps=[] if base=='sleep-6' else g['screens'][0]['steps']
    if key in ('txt','txt-cover'):steps=['press:confirm','press:down','press:confirm','wait:8']
    if key=='recapture':steps=steps+['wait:8']
    if key=='timeout':
        action=['wait-log:Auto-sleep triggered']
    else:
        action=['press:power:1600']
    name='sl3-'+key
    suite['groups'].append(dict(id=name,fixture=fixture or g['fixture'],
        settings=dict(g['settings'],sleepScreen=mode,**(overrides or {})),
        config_files={'sl3-exit.json':{}} if key=='exit' else {},
        screens=[dict(id=name,activity='Sleep',steps=steps+['heap:entry']+action)]))
for key,base in [('exit','sleep-6'),('list','files'),('keyboard','keyboard-layers'),('epub','reader'),('percent','percent'),('xtc','xtc'),('recapture','image')]:
    add(key,base)
for key,base,n in [('interval','display',8),('toolbar','toolbar',2),('file-dialog','files',3)]:
    add(key,base)
    g=sources[base]
    suite['groups'][-1]['screens'][0]['steps']=sum([row['steps'] for row in g['screens'][:n]],[])+['heap:entry','press:power:1600']
add('txt','xtc' ,6,'sl3-txt')
add('txt-cover','xtc',3,'sl3-txt')
add('epub-cover','reader',3,'sl3-epub')
add('alpha','sleep-6',7,'sl3-alpha')
add('gray','sleep-6',7,'sl3-gray')
add('bad','sleep-6',2,'sl3-bad')
add('history','sleep-6',2,'sl3-history')
add('manual','sleep-6',0,overrides=dict(sleepTimeoutMinutes=1,quickResumeSleepScreen=1))
add('timeout','sleep-6',0,overrides=dict(sleepTimeoutMinutes=1,quickResumeSleepScreen=1))
add('keyboard-overlay','keyboard-layers',7,'sl3-large')
add('keyboard-alpha','keyboard-layers',7,'sl3-alpha')
add('percent-overlay','percent',7,'sl3-percent')
add('reader-index-failed','reader',7,'sl3-reader-index-failed')
suite['groups'][-1]['screens'][0]['steps']=[
    'press:confirm','press:confirm','wait-log:Failed during incremental section build',
    'wait-quiet:1','heap:entry','press:power:1600']
original=fixtures.prepare
def prepare(case,kind='empty',*args):
    if not kind.startswith('sl3-'):return original(case,kind,*args)
    a=case/'assets'
    if kind=='sl3-reader-index-failed':
        import chapter_fixtures
        assets=chapter_fixtures.prepare(case,'reader+malformed-chapter')
        art=a/'sleep-overlay.png'
        chapter_fixtures.overlay_png(art,'rgba',96,128)
        return assets+[(art,'/')]
    if kind in ('sl3-txt','sl3-epub'):
        src=original(case,'home-cold-covers')
        keep=('.txt','.jpg') if kind=='sl3-txt' else ('.epub',)
        return [(f,t) for f,t in src if f.suffix in keep]
    if kind=='sl3-percent':
        assets=original(case,'reader')
        # Hide overlay art from Files while keeping it available in sleep.
        d=a/'.sleep-overlay'
        d.mkdir()
        fixtures.bitmap(d/'art.bmp')
        return assets+[(d,'/')]
    a.mkdir(exist_ok=True)
    if kind=='sl3-alpha':
        import zlib,struct
        def chunk(name,data):
            return struct.pack('>I',len(data))+name+data+struct.pack('>I',zlib.crc32(name+data))
        data=bytearray()
        for y in range(128):
            data.append(0)
            for x in range(96):
                data.extend([((x//24+y//32)%4)*85]*3+[0 if x<32 else 128 if x<64 else 255])
        (a/'sleep-overlay.png').write_bytes(b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>IIBBBBB',96,128,8,6,0,0,0))+chunk(b'IDAT',zlib.compress(data))+chunk(b'IEND',b''))
    elif kind=='sl3-large':
        (a/'sleep-overlay.png').write_bytes(Path('test/plugin_picker_layout/fixtures/picker.png').read_bytes())
    elif kind=='sl3-gray':fixtures.bitmap(a/'sleep-overlay.bmp')
    elif kind=='sl3-bad':(a/'sleep.bmp').write_bytes(b'BM')
    elif kind=='sl3-history':
        d=a/'.sleep'
        d.mkdir()
        fixtures.bitmap(d/'art.bmp')
    else:raise ValueError(kind)
    return [(p,'/') for p in sorted(a.iterdir())]
import fixture_ext
fixture_ext.extend(suite)
fixtures.prepare=lambda case,kind="empty",*args: fixture_ext.seed(case,kind,prepare(case,kind,*args))
original_steps=capture.steps_for
def steps(group,machine):
    run=original_steps(group,machine)
    if group['id']=='sl3-interval':
        # The last Confirm can return before the interval dialog is allocated.
        at=run.index('heap:entry')
        run[at:at]=['wait-log:Floating interval bands=','wait-quiet:1']
    if machine=="x4" and group["id"] in ("sl3-manual","sl3-timeout","sl3-sd","sl3-oom"):
        # X4 ready can take over a guest minute, longer than this timeout.
        assert run[0]=="ready"
        run[:1]=["wait-log:Home bands=","wait:2"]
    if group["fixture"]=="xtc":
        run.insert(run.index("press:power:1600")-(1 if "heap:entry" in run else 0),"wait:8")
    if 'heap:entry' not in run and 'press:power:1600' in run:
        run.insert(run.index('press:power:1600'),'heap:entry')
    return run+['heap:last']
capture.steps_for=steps
if __name__=='__main__':
    assert (root/'../../platformio.local.ini').exists()
    if '--shard' not in sys.argv:
        tmp=root/'screens.sl3.json'
        tmp.write_text(json.dumps(suite,indent=2)+'\n')
        tmp.replace(root/'screens.json')
    build,identity,out,*extra=sys.argv[1:]
    tools=json.loads(Path(identity).read_text())
    run=capture.subprocess.Popen
    def observed(cmd,*a,**kw):
        if isinstance(cmd,list) and cmd[:2]==[tools['cli'],'run']:
            case=Path(cmd[cmd.index('--out')+1]).parent
            cmd.extend(['--qemu-arg=-plugin',f"--qemu-arg={tools['wire_plugin']},out={case}/wire.txt",
                '--qemu-arg=-trace','--qemu-arg=sdbus_command',
                '--qemu-arg=-trace','--qemu-arg=ssi_sd_latency'])
        return run(cmd,*a,**kw)
    capture.subprocess.Popen=observed
    sys.argv=['capture','--gdb',str(Path(__file__).parent/'gdb'),'--build',build,'--emulator-identity',identity,'--out',out,*extra]
    if '--help' in sys.argv: capture.main()
    if '--matrix' in sys.argv:
        # As matrix.py, run one independent shard per machine and polarity.
        import concurrent.futures,subprocess
        extra.remove('--matrix')
        def shard(key):
            machine,dark=key
            target=out+'-'+machine+'-'+dark
            with open(target+'.log','w') as f:
                code=subprocess.call([sys.executable,'-B',__file__,build,identity,target,'--shard','--machines',machine,'--dark',dark,*extra],stdout=f,stderr=f)
                print(target,code,flush=True)
                return code
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            raise SystemExit(max(pool.map(shard,[(m,d) for m in ['x3','x4'] for d in ['0','1']])))
    if '--shard' in sys.argv:sys.argv.remove('--shard')
    capture.main()
