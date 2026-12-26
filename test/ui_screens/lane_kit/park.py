from launch import *
import slots,tempfile,time
from fixture_ext import freeze_mtime
def pilot(q,build,machine,dark,mode):
 q.mkdir(parents=True)
 elf=build/'firmware.elf'
 def dis(start,n):
  return subprocess.check_output(['riscv32-esp-elf-objdump','-Cd',f'--start-address={start}',f'--stop-address={start+n}',elf],text=True)
 iram=subprocess.check_output(['riscv32-esp-elf-objdump','-d','-j','.iram0.text',elf],text=True)
 halt='0x'+re.search(r'^([0-9a-f]+):\s+a001\s',iram,re.M)[1]
 assets=[]
 script='mark:begin'
 if mode=='recover':
  assets=prepare(q,'reader')
  labels=subprocess.check_output(['riscv32-esp-elf-nm','-nC',elf],text=True)
  addr=int(re.search(r'^([0-9a-f]+) [Tt] <xp_ffi::app::epub::EpubSession>::load_book$',labels,re.M)[1],16)
  text=dis(addr,2500)
  before,after=re.findall(r'li\s+a0,276\n\s*(\w+):[^\n]+\n(?:[^\n]+\n)?\s*(\w+):\s+\w+\s+beqz\s+a0',text)[0]
  code=f'''hbreak *0x{before}
set $hits=0
commands
silent
if $a0 != 276
 quit 1
end
set $hits=$hits+1
set $a0=0
set $pc=0x{after}
continue
end
hbreak *xp_native_restore_navigation
continue
if $hits != 2
 quit 1
end
printf "Load failures %u\\n",$hits
thbreak *$ra
continue
if $a0 != 1
 quit 1
end
echo Restored\\n'''
 elif mode=='boot':code='hbreak *logStartupActivity if $a1 == 0\ncontinue'
 else:
  code='hbreak src/main.cpp:loop()\ncontinue';script='hmp:eject -f sd-card'
 cfg={'settings.json':dict(suite['settings'],screenInverted=dark,orientation=0),'state.json':dict(showBootScreen=True)}
 if mode=='recover':cfg['state.json'].update(lastSleepFromReader=True,openEpubPath='/Oracle.epub')
 for k,v in cfg.items():
  (q/k).write_text(json.dumps(v)+'\n');assets.append((q/k,'/.crosspoint'))
 run=q/'run'
 with tempfile.TemporaryDirectory() as tmp:
  sock=Path(tmp)/'qemu.sock'
  cmd=[ID['cli'],'run',str(build),'--machine',machine,'--qemu',str(Path(ID['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:00','--timeout','60','--settle','0','--panel-idle','0','--out',str(run),'--hold','--hold-timeout','75','--qemu-arg=-plugin',f"--qemu-arg={ID['wire_plugin']},out={q}/wire.txt",'--qemu-arg=-gdb',f'--qemu-arg=unix:{sock},server=on,wait=off','--qemu-arg=-S']
  for p,target in assets:cmd+=['--put',str(p)+'='+target]
  (q/'park.gdb').write_text(f'set pagination off\nset confirm off\nset remotetimeout 30\nfile {elf}\ntarget remote {sock}\n'+code+'\nset $pc='+halt+'\ndetach\nquit\n')
  with open(q/'stdout','w')as out,open(q/'stderr','w')as err,open(q/'gdb.log','w')as dbg:
   proc=subprocess.Popen(cmd+[script],stdout=out,stderr=err)
   try:
    for _ in range(400):
     if sock.exists():break
     time.sleep(.05)
    freeze_mtime(run/'card.img')
    subprocess.run([K/'gdb-wrapper','--batch','-x',q/'park.gdb'],stdout=dbg,stderr=dbg,check=True,timeout=50)
    subprocess.run([ID['cli'],'do','--session',run,'shot:park','heap:park'],stdout=out,stderr=err,timeout=30,check=True)
   finally:
    stop=subprocess.Popen([ID['cli'],'stop','--session',run],stdout=out,stderr=err)
    try:proc.wait(timeout=15)
    except subprocess.TimeoutExpired:proc.terminate();proc.wait()
    stop.wait(timeout=15)
 ev=records(run/'run.jsonl')
 h,=[e for e in ev if e.get('step')=='heap'];s,=[e for e in ev if e.get('step')=='shot']
 a=panel(q)
 return dict(heap=[h['free'],h['min_free'],h['largest']],pixels=s['pixels_sha256'],cs=len(a)-1,wire=digest(a),files={n:sha(data)for n,data,_ in files35(q)})
for machine in ('x3','x4'):
 for dark in (0,1):
  for mode in ['boot','recover','sd']:
   name=f'{machine}-{dark}-{mode}'
   root=D/os.environ['DEST']/name
   if (root/'pair.json').exists():continue
   if len(sys.argv)>1 and name not in sys.argv[1:]:continue
   with slots.slot():
    pair=[pilot(root/side,D/'retained'/('ref-ui' if repo==D/'ref' else 'ui'),machine,dark,mode)for side,repo in [('old',D/'ref'),('new',Path.cwd())][:1 if 'REFONLY' in os.environ else 2]]
   (root/'pair.json').write_text(json.dumps(pair))
   print(name,pair[0]['heap'],pair[0]['cs'],[k for k in pair[0]if pair[0][k]!=pair[-1][k]],flush=True)
