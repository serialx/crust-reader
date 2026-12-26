import replay as rp,subprocess,json,sys,os,shutil,hashlib,re,concurrent.futures,csv,time
from pathlib import Path
from fat35 import files35
from paired import panel,sha,digest,lines
from fixture_ext import freeze_mtime
from PIL import Image
D=Path(os.environ['D']); W=D/'W'
cmd=json.load(open(os.environ['ID']))
both={'old':D/'parent-ui'} if 'REFONLY' in os.environ else {'old':D/'parent-ui','new':D.parent/'retained/ui'}
groups={g['id']:g for g in rp.suite['groups']}
scenarios={}
for i in (0,1,2,3,4,5,7,8):scenarios['vcom'+str(i)]=('sleep-'+str(i),0,i,False)
for i in range(9):scenarios['mode'+str(i)]=('sleep-'+str(i),0,i,False)
for key,group,n in [('home','general',1),('files','files',1),('lib','library',1),('settings','general',2),('child','display',1),('keyboard','keyboard-layers',1),('dialog','files',3),('epub','reader',1),('menu','reader',2),('xtc','xtc',1),('txt','sl3-txt',1),('toolbar','toolbar',2),('viewer','image',1)]:
 for auto in [True,False]:
  if not auto and key=='home':continue
  scenarios[('auto-' if auto else 'key-')+key]=(group,n,6,auto)
for j in (3,4,8):scenarios['xtc'+str(j)]=('xtc',1,j,False)
for key in ['multi','oversize','regular','mono','stale','damaged','cover-overlay','cover-gray','overlay-missing']:
 scenarios[key]=('xtc' if key.startswith('cover-') else 'general',1,8 if key.startswith('cover-') else 7 if key.startswith('overlay-') else 0 if key=='stale' else 2,False)
def prepare(case,b,dark,k):
 group,n,mode,auto=scenarios[k]
 g=groups[group];assets=rp.prepare(case,g['fixture'])
 a=case/'assets';a.mkdir(exist_ok=True)
 state=dict(showBootScreen=True)
 if k=='multi':
  folder=a/'.sleep';folder.mkdir()
  for j in range(3):Image.new('RGB',(128,96),(j*70,)*3).save(folder/f'pick{j}.bmp')
  assets.append((folder,'/'));state.update(sleepLcgCount=(2<<16)+3,sleepLcgState=(1<<16)+0)
 if k in ('regular','mono','oversize','damaged','cover-gray','cover-overlay'):
  f=a/('sleep-overlay.bmp' if k.startswith('cover-') else 'sleep.bmp')
  if k=='mono':rp.fixtures.mono_bitmap(f)
  elif k=='damaged':f.write_bytes(b'BM')
  elif k=='oversize':Image.new('RGB',(10000,80),'white').save(f)
  else:rp.fixtures.bitmap(f,k=='cover-overlay')
  assets.append((f,'/'))
 if k=='stale':
  f=a/'sleep_frame.bin';f.write_bytes(b'1'*48000);assets.append((f,'/.crosspoint'))
 settings=dict(rp.suite['settings'],orientation=0,screenInverted=dark)
 settings.update(g.get('settings',{}));auto=auto or k.startswith("vcom")
 settings.update(sleepScreen=mode,sleepTimeoutMinutes=1 if auto else 30)
 for name,data in [('settings',settings),('state',state)]:
  p=case/(name+'.json');rp.capture.save(p,data);assets.append((p,'/.crosspoint'))
 seq=['wait-log:Home bands=','wait:3'] if auto else ['ready']
 if group=='sl3-txt':seq+=['press:confirm','press:down','press:confirm','wait:8']
 else:
  for r in g['screens'][:n]:
   seq+=r['steps']
   if 'wait-log:Page render' in r['steps']:seq+=['wait-quiet:2','wait:3']
  if group=='toolbar':seq+=['wait-log:Reader toolbar bands=']
  if k.endswith('-menu'):seq+=['wait-log:Entering activity: EpubReaderMenu']
 seq+=['wait:6','wait-quiet:1','mark:pre','shot:origin','heap:entry']
 seq+=['wait-log:Auto-sleep triggered'] if auto and k!='auto-keyboard' else (['wait:85','mark:inhibited','shot:inhibited'] if auto else [])+['press:power:1600']
 seq+=['wait-log:Entering deep sleep','wait-quiet:1','mark:asleep','shot:asleep','heap:sleep','press:power:1500','wait-log:Entering activity:','wait:10','wait-quiet:2','mark:wake','shot:wake','heap:wake']
 (case/'steps').write_text('\n'.join(seq)+'\n')
 return assets
def observe(q,auto):
 r=q/'run';lines0=lines(r/'console.jsonl');s=lines(r/'run.jsonl')
 logs=[x['line'] for x in lines0]
 assert any('Auto-sleep triggered' in l for l in logs)==auto
 acts=[x.split('Entering activity: ')[-1]for x in logs if 'Entering activity: ' in x]
 assert 'Sleep' in acts and acts[-1]!='Sleep' and sum(l.startswith('ESP-ROM:') for l in logs)==2,acts
 wire=panel(q);heap={x['name']:[x[j]for j in ('free','min_free','largest')] for x in s if x.get('step')=='heap'}
 assert len(heap)==3
 shots={p.stem:sha(p.read_bytes())for p in (r/'shots').glob('*.png')}
 files={n:sha(data)for n,data,_ in files35(q) if n.startswith('/.crosspoint/') and n.lower().endswith(('state.json','book.bin','sleep_frame.bin','.bmp','progress.bin'))}
 return dict(acts=acts,heap=heap,wire=digest(wire),cs=len(wire),files=files,shots=shots,refresh=[x['panel_refreshes']for x in s if x.get('step')=='mark'])
def run(item):
 b,dark,k=item; case=D/os.environ.get('WAKE_DIR','wake')/(b+'-'+str(dark)+'-'+k)
 if (case/'pair.json').exists():return
 case.mkdir(exist_ok=False,parents=True)
 assets=prepare(case,b,dark,k)
 result=[]
 for side,build in both.items():
  q=case/side;q.mkdir()
  args=[cmd['cli'],'run',str(build),'--machine',b,'--qemu',str(Path(cmd['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:00','--input-quiet','200','--timeout','65','--out',str(q/'run'),'--script',str(case/'steps'),'--qemu-arg=-plugin',f"--qemu-arg={cmd['wire_plugin']},out={q}/wire.txt",'--qemu-arg=-D','--qemu-arg='+str(q/'panel.trace'),'--qemu-arg=-trace','--qemu-arg=uc8279_refresh']
  for f,path in assets:args+=['--put',str(f)+'='+path]
  if k.startswith('vcom'):
   import types
   fault=types.ModuleType('force_usb')
   raw=Path('test/ui_screens/fault.py').read_text()
   raw=raw.replace("        elif fault == 'wifi-scan':",'''        elif fault in ('old','new'):
            script=case/'vcom.gdb'
            import re as vre
            code=subprocess.check_output(['riscv32-esp-elf-objdump','-Cd','--disassemble=xp_native_sleep_vcom',str(build/'firmware.elf')],text=True)
            pc,=vre.findall(r'([a-f0-9]{8}):[^\\n]*beqz.*a0,',code)
            entry,=vre.findall(r'([a-f0-9]{8}) <freeink::FreeInkDisplay::refreshVcom',code)
            commands=f'thbreak *0x{pc}\\ncontinue\\nset $a0=1\\nthbreak *0x{entry}\\ncontinue\\necho VCOM confirmed\\ndetach\\nquit'
        elif fault == 'wifi-scan':''')
   raw=raw.replace("if grid or fault != 'wifi-scan':","if grid or fault not in ('wifi-scan','old','new'):").replace("            script=case/'vcom.gdb'",'''            script=case/'vcom.gdb'
            before_attach = f\'''python
import time
with open({str(stdout.name)!r}, 'rb') as events:
    while b'heap:entry' not in events.read():
        time.sleep(.005)
        events.seek(0)
time.sleep(.05)
end
\'''
''')
   exec(raw,fault.__dict__)
   args[2]=str(W/('parent' if side=='old' else 'candidate')/'.pio/build/ui_oracle')
  with open(q/'stdout.jsonl','w') as out,open(q/'err','w') as err:
   if k.startswith('vcom'):
    rc=fault.run_with_breakpoint(args,Path(args[2]),q,out,err,Path(__file__).parent/'gdb',side)
    assert 'VCOM confirmed' in (q/'gdb.log').read_text() and 'SIGINT' not in (q/'gdb.log').read_text() and (q/'gdb.log').read_text().count('Temporary breakpoint')==2
   elif assets[:-2] and k!='stale':
    import fault
    rc=fault.run_with_breakpoint(args,build,q,out,err,Path(__file__).parent/'gdb','sl3-clock')
   else:rc=subprocess.run(args,stdout=out,stderr=err).returncode
  assert rc==0,(q,rc)
  result.append(observe(q,(scenarios[k][3] and k!="auto-keyboard") or k.startswith("vcom")))
 (case/'pair.json').write_text(json.dumps(result))
 if len(result)<2:return
 x,y=result
 print(case.name,x['acts'][-3:],x['refresh'],[n for n in x if n!='heap' and x[n]!=y[n]],flush=True)
def job(key):
 try:run(key)
 except Exception as ex:
  import traceback
  print('ERR',key,repr(ex),traceback.format_exc(),flush=True)
if __name__=='__main__':
 items=[(b,p,k)for k in (sys.argv[1:] or scenarios) for b in ('x3','x4')for p in (0,1)]
 with concurrent.futures.ThreadPoolExecutor(max_workers=int(os.environ.get('WORKERS','4')))as pool:list(pool.map(job,items))
