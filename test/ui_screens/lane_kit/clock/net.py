import json,hashlib,subprocess,sys,shutil
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
D=Path(__file__).resolve().parent
gdb=D.parents[1]/'keep/gdb-wrapper'
if not gdb.is_file():
 raise SystemExit(f'Missing clock GDB wrapper {gdb}. Run lanes.py with --gdb.')
sys.path[:0]=['test/ui_screens','test/panel_reference']
from capture import activity_at, records, save, sha, steps_for
from fixtures import prepare
from reference import wire
tools=json.load(open('/tmp/crust/emu/emulator-identity.json'))
for key in ('cli','qemu','wire_plugin'):assert sha(Path(tools[key]))==tools[key+'_sha256']
suite=json.load(open('test/ui_screens/screens.json'))
groups={g['id']:g for g in suite['groups']}
def snap(name):return ['wait-quiet:2','shot:'+name,'heap:'+name]
up,down,ok,back=['press:'+x for x in ('up','down','confirm','back')]
def steps(name,board):
 if name.startswith('suite-'):
  steps=[]
  for step in steps_for(groups[name[6:]],board):
   steps.append(step)
   if step.startswith('shot:'):steps.append('heap:'+step[5:])
  return steps
 s=['ready']+snap('home')+[up,ok]+snap('root')
 if name=='sections':
  for i,a in enumerate(['general','display','reader','controls','library','network']):
   s+=([down] if i else [])+[ok]+snap(a)+[back]+snap('return-'+a)
  return s
 s+=[ok]+snap('section')+[down]*4
 if name=="stock-x4":
  return s+snap('no-clock')
 if name in ('live','picker'):
  for i in '12':
   s += [ok]+snap('clock'+i)+[ok]+snap('picker'+i)+[down]*3+snap('scroll'+i)+[back]+snap('cancel'+i)
   s += [ok,down,ok]+snap('set'+i)
   for item in ['dst','format','header']: s += [down,ok]+snap(item+i)
   s += [back]+snap('return'+i)
  return s
 s += [ok]+snap('menu')+[up,ok]
 s+=['mark:scan-started','wait-log:Wi-Fi bands=','wait-log:Wi-Fi bands=']+snap('wifi')
 if name=='cancel':return s+[back,'wait:8']+snap('cancel')
 s += [ok,'wait-log:Starting NTP sync','shot:syncing','heap:syncing','wait-log:RTC set to|NTP sync timed out']
 return s+snap(name)+[back,'wait:8']+snap('returned')
def card(case,name,board):
 cfg=case/'config';cfg.mkdir(parents=True)
 group=groups[name[6:]] if name.startswith('suite-') else {}
 settings=dict(suite['settings'],orientation=orientation,screenInverted=dark)
 settings.update(group.get('settings',{}))
 settings.update(clockHasBeenSynced=1)
 if True: (cfg/'ui-oracle-case.txt').write_text('sc2'+name[0])
 save(cfg/'settings.json',settings)
 for k,v in group.get('config_files',{}).items():save(cfg/k,v)
 save(cfg/'state.json',dict(showBootScreen=True))
 assets=prepare(case,group.get('fixture','reader' if name in ('dictionary','toggle','rebuild') else 'empty'))
 if name=='dictionary':
  other=case/'assets'/'Another'
  shutil.copytree(case/'assets'/'Oracle',other)
  for f in other.iterdir():f.rename(other/('Another'+f.suffix))
  assets.append((other,'/.dictionaries'))
 seed=case/'seed.img'
 subprocess.run([tools['cli'],'sd','new',str(seed)],stdout=subprocess.DEVNULL,check=True)
 for p,to in [(x,'/.crosspoint') for x in sorted(cfg.iterdir())]+assets:
  subprocess.run([tools['cli'],'sd','put',str(seed),str(p),'--to',to],stdout=subprocess.DEVNULL,check=True)
 return seed
def capture(path,build,board,script,seed,quiet):
 cmd=[tools['cli'],'run',str(build),'--machine',board,'--qemu',str(Path(tools['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:17','--input-quiet',str(quiet),'--timeout','90','--out',str(path/'emu'),'--script',str(script),'--no-frames','--sd',str(seed),'--qemu-arg=-plugin',f"--qemu-arg={tools['wire_plugin']},out={path}/wire.txt",'--qemu-arg=-D','--qemu-arg='+str(path/'sd.trace')]
 if True:cmd+=['--settle','0','--panel-idle','0']
 for event in ('sdcard_read_block','sdcard_write_block'):cmd+=['--qemu-arg=-trace','--qemu-arg='+event]
 path.mkdir()
 save(path/'command.json',cmd)
 import socket,threading,struct,fault
 cmd+=['--wifi']
 udp=socket.socket(type=socket.SOCK_DGRAM)
 udp.bind(('127.0.0.1',18123))
 udp.settimeout(0.25)
 done=threading.Event()
 count=[]
 def serve():
  while not done.is_set():
   try:request,origin=udp.recvfrom(64)
   except socket.timeout:continue
   if len(request)!=48 or request[0]!=0x23:continue
   count.append(1)
   if '-success-' in path.parent.name:
    response=bytearray(48)
    response[:2]=bytes([0x24,1])
    response[24:32]=request[40:48]
    response[40:44]=struct.pack('>I',1767258017+2208988800)
    udp.sendto(response,origin)
 thread=threading.Thread(target=serve)
 thread.start()
 try:
  with open(path/'run.log','w') as f,open(path/'stderr.log','w') as err:
   if '-picker-' in path.parent.name: code=subprocess.run(cmd,stdout=f,stderr=err).returncode
   else: code=fault.run_with_breakpoint(cmd,build,path,f,err,gdb,'wifi-scan')
 finally:
  done.set();thread.join();udp.close()
  save(path/'packets.json',len(count))
 assert code==0, code
 assert len(count)==int('-success-' in path.parent.name or '-failure-' in path.parent.name)

 console=records(path/'emu/console.jsonl'); events=records(path/'emu/run.jsonl')
 shots=[(e['name'],activity_at(console,e['t'])) for e in events if e.get('step')=='shot']
 print(path.parent.name,path.name,shots,flush=True)
 frames,resets,triggers=wire(path/'wire.txt',0x12 if board=='x3' else 0x20)
 sd=[l for l in (path/'sd.trace').read_text().splitlines() if 'sdcard_' in l]
 assert sd
 hashes={f.name:sha(f) for f in (path/'emu/shots').glob('*.png')}
 assert len(hashes)==len(shots)
 sys.path.insert(0,str(D.parent/'B/E'))
 from fat35 import files35
 (path/'run').symlink_to('emu')
 files={n:hashlib.sha256(data).hexdigest() for n,data,_ in files35(path)}
 result=dict(shots=shots,hashes=hashes,files=files,triggers=triggers,records=len(frames),sd=len(sd),timeouts=sum(e.get('input_quiet_reached') is False for e in events))
 save(path/'summary.json',result)
 return frames,sd,resets,result
def fixture(name,board):
 return name in ('success','failure','drop') or board=='x4' and name!='stock-x4'
def pair(args):
 name,board=args
 if name=='stock-x4' and board=='x3':return
 quiet=groups[name[6:]].get('input_quiet_ms',200) if name.startswith('suite-') else 200
 folder=D/sys.argv[1]/f'{board}-{name}-o{orientation}-d{dark}'
 seed=card(folder,name,board)
 script=folder/'steps.txt'
 script.write_text('\n'.join(steps(name,board))+'\n')
 a,s,r,x=capture(folder/'before',D/'before'/('loop'),board,script,seed,quiet)
 if 'REFONLY' in os.environ:return
 b,t,u,y=capture(folder/'after',D/'after'/('loop'),board,script,seed,quiet)
 result=dict(wire=a==b,png=x['hashes']==y['hashes'],shots=x['shots']==y['shots'],sd=s==t,files=x['files']==y['files'],reset_timestamps_equal=r==u,reset_positions=[i for i,f in enumerate(a) if f=="RESET"]==[i for i,f in enumerate(b) if f=="RESET"],frames=len(a),triggers=x['triggers'],sd_records=len(s))
 save(folder/'compare.json',result)
 if False:
  (D/sys.argv[1]/'stop').write_text(str(folder))
  raise ValueError('wire difference '+str(folder))
 if False:
  for file in folder.rglob('*.img'): file.unlink()

 print(folder.name,result,flush=True)
import os
for dark in map(int,sys.argv[2]):
 for orientation in map(int,os.environ.get('L17_ORIENT','0')):
  jobs=[]
  for name in sys.argv[3:]:
   group=groups[name[6:]] if name.startswith('suite-') else {}
   if orientation and not group.get('rotates'):continue
   for b in group.get('machines',['x3','x4']):
    
    if os.environ.get('L17_BOARD',b)!=b:continue
    jobs.append((name,b))
  for job in jobs:pair(job)
