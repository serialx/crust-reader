from plan import *
import time,subprocess,os,fcntl,concurrent.futures,threading,traceback,queue
from paired import panel,digest,sha,lines
from fat35 import files35
sys.path.insert(0,'test/panel_reference'); P=sys.executable; ID=D.parent/'emu/emulator-identity.json'
builds=[D/'retained'/u for u in ['ref-ui','ui']]
def run(t,n,base,slot,ext,env={}):
 base.mkdir(parents=True)
 def execute(args,cwd=C,**kw):
  with open(base/'log','a') as log:
   print(*args,file=log,flush=True)
   subprocess.run([P,'-B',*args],cwd=cwd,env=dict(os.environ,PYTHONPATH=str(D/'hook'),LOCKED='1',**env,**kw,**({'REFONLY':'1'} if ext else {})),stdout=log,stderr=subprocess.STDOUT,timeout=None,check=True)
 builds2=builds[:1 if ext else 2]
 if t=='full' and n.endswith('-clippings'):builds2=[D/'fixed-clock'/x/'.pio/build/ui_oracle' for x in ('r1','tip')]
 paths=[]; more=[]
 if t in ('cold','warm'):
  from paired import observed
  m,o,d,g=n.split('-',3)
  for i,side in enumerate(['parent','candidate'][:1 if ext else 2]):
   out=base/side
   kw={} if t=='cold' else dict(SL3_SEED=str(D/'B/seeds'/('candidate' if i==0 else 'parent')))
   execute([D/'B/E/replay.py','.pio/build/ui_oracle',ID,out,'--shard','--machines',m,'--dark',d[1],'--groups',g],cwd=D/'B/W'/side,**kw)
   a,=json.load(open(out/'manifest.json'))['runs']
   fields,_=observed(out,a,D/'B/seeds'/side if t=='cold' and 'parallel' in base.parts else None)
   more.append({k:digest(v) for k,v in fields.items() if k not in ['wire','files']})
   more[-1].update(inputs=digest([a[k] for k in ['input_sha256','script_sha256','contract']]))
   paths.append(out/n)
 elif t=='wake':
  execute([D/'B/E/wake-observe.py',n],WAKE_DIR=str(base),D=str(D/'B'),ID=str(ID))
  pair=json.load(open(base/n/'pair.json'))
  more=[dict(acts=x['acts'],refresh=x['refresh']) for x in pair]
  paths=[base/n/s for s in ('old','new')]
 elif t in ('full','exp','update','rename','grid'):
  for i,b in enumerate(builds2):
   out=base/str(i)
   if t=='update':
    execute([D/'up/capture_up.py',b,out,n],D=str(D/'up'))
   elif t=='rename':
    execute([D/'rename.py',b,ID,out,n])
   else:
    m,o,d,k=n.split('-',3)
    execute([D/'h'/'test/ui_screens/capture.py','--build',b,'--emulator-identity',ID,'--out',out,'--machines',m,'--orientations',o[1],'--dark',d[1],'--gdb',K/'gdb-wrapper']+(['--themes','0','1','2','3','4','--groups',*expanded] if t=='exp' else ['--themes',n[-1],'--groups','transfer'] if t=='grid' else []),ONLY_NAMES=n)
   paths.append(out/n)
 elif t=='guard':
  kind='timeout' if n.endswith(('-down','-up')) else 'wake' if n.endswith('-xtc') else 'web'
  try:execute(['test/ui_screens/guard_pair.py',kind+'/'+n,*builds,'--emulator-identity',ID,'--out',base/'guard','--gdb',K/'gdb-wrapper'])
  except subprocess.CalledProcessError:
   if 'Strict differences' not in (base/'log').read_text(): raise
  paths=[base/'guard'/s for s in ('parent','candidate')]
  more=[json.load(open(p/'result.json')) for p in paths]
 elif t in ('opds','cancel'):
  if t=='cancel':builds2=[D/'retained'/s for s in ['p-join','c-join']][:len(builds2)]
  execute([D/'opds/isolated.py',*(builds2 if not ext else builds),ID,base/'op','--port',str((48300 if t=='cancel' else 48400)+slot),n])
  for r in csv.DictReader(open(base/'op/panel.tsv'),delimiter='\t'):
   paths.append(base/'op'/r['build']/n)
   more.append({k:r[k] for k in ['details','confirm','expected_details','expected_confirm','triggers']})
 elif t=='clock':
  b,k,o,d=n.split('-');execute([D/'clock/net.py',base,d[-1],k],L17_BOARD=b)
  paths=[base/n/s for s in ('before','after')]
  if not ext:
   r=json.load(open(base/n/'compare.json'))
   assert r['sd'] and r['reset_positions']
  more=[dict(packets=json.load(open(q/'packets.json'))) for q in paths[:len(builds2)]]
 else:
  file={'returns':'warm37','custom':'customrun','plugin':'local'}.get(t,t)
  execute([D/(file+'.py'),*([base] if t in ('web','plugin','complete') else []),n],DEST=str(base),LAUNCH=str(base))
  pair=json.load(open(base/n/'pair.json'))
  more=[{k:v for k,v in r.items() if k in ('calls','shots','forwarder_notes')} for r in pair]
  paths=[base/n/s for s in {'custom':['parent','candidate'],'plugin':['before','after'],'complete':['before','after']}.get(t,['old','new'])]
 assert len(paths)>=len(builds2)
 if t in ('full','exp','grid','rename') and not ext:
  import compare
  comp=compare.compare(base/'0',base/'1')
  (base/'compare.json').write_text(json.dumps(comp))
 result=[read(t,q,more[i] if more else {}) for i,q in enumerate(paths[:len(builds2)])]
 if t in ('full','exp','grid','rename') and not ext and not comp['passed']: result[1]['strict']=False;result[0]['strict']=True
 return result
def read(t,q,r):
 if (q/'wire').exists():(q/'wire.txt').symlink_to('wire')
 if t=='full' and q.name.endswith(('-boot','-sd-error')):
  import re
  wire=[re.sub(r'^RESET [0-9]+$', 'RESET',x) for x in (q/'wire.txt').read_text().splitlines()]
  r['trace_complete']=bool(wire and wire[-1]=='END')
 else:wire=panel(q)
 r.update(wire=digest(wire),intervals=len(wire)-1,files={n:sha(b) for n,b,_ in files35(q)})
 events=lines(q/'run/run.jsonl')
 import re
 from paired import sd
 logs=lines(q/'run/console.jsonl')
 modes=[];timings=[]
 for e in logs:
  line=e.get('line','')
  if a:=re.search(r'\[SSD1677\] (FULL|HALF|FAST) refresh (\d+)ms (\(ctrl2=.*)',line):
   modes.append(a[1]+' '+a[3]);timings.append(int(a[2]))
  if a:=re.search(r'\[EPD\] (displayBuffer mode=\d+|displayGrayBuffer|displayWindow)',line):modes.append(a[1])
 r.update(modes=modes,timing=timings)
 if t=='wake':
  assert '(DSLEEP)' in (q/'run/console.jsonl').read_text()
  cmds=sd(q); assert cmds
  r.update(sd=digest(cmds),operations=len(cmds))
 if t=='web':
  for i,a in enumerate(r['calls']):
   if a[1] in ('/incomplete.txt','/chunk.txt','/upload'):
    assert a[2]==(404 if a[0]=='GET' else 411),a
 if t=='clock':r.update(shots=json.load(open(q/'summary.json'))['shots'],sd=digest([l for l in (q/'sd.trace').read_text().splitlines() if 'sdcard_' in l]))
 if t in ('cold','warm'):r['operations']=len(sd(q))
 if t=='full' and q.name.endswith(('-boot','-sd-error')) and 'INCOMPLETE' in str(wire): r['trace_complete']=False
 if r.get('trace_complete',True):
  import reference
  machine='x3' if 'x3' in str(q) else 'x4'
  frames,_,triggers=reference.wire(q/'wire.txt',0x12 if machine=='x3' else 0x20)
  r.update(cs=sum(l!='RESET' for l in frames),nbytes=sum(int(l.split()[1]) for l in frames if l!='RESET'),trigger_count=triggers)
  if 'triggers' in r:assert int(r['triggers'])==triggers
 
 r['pixels']=[[e['name'],e['pixels_sha256']] for e in events if e.get('step')=='shot']
 r['heap']=[[e['name'],e['free'],e['min_free'],e['largest']] for e in events if e.get('step')=='heap']
 assert r['pixels'] and (r['heap'] or q.name.endswith('-boot'))
 for e in events:
  if e.get('step')=='heap':
   assert [(x['free'],x['min_free']) for x in e['heaps'] if x['name']=='RTC']==[(2224,2224)]
   assert e['free']==e['dram_free']+2224 and e['largest']==e['dram_largest'] and e['min_free']==sum(x['min_free'] for x in e['heaps'])
 assert all(e.get('ok') and not any(a['corrupt'] for a in e['heaps']) for e in events if e.get('step')=='heap')
 if t in ('full','exp','update','rename','grid'):
  if t=='update':screens=json.load(open(q/'result.json'))
  else:
   a,=json.load(open(q.parent/'manifest.json'))['runs']
   r['inputs']=digest([a[k] for k in ['input_sha256','script_sha256','contract']]);screens=a['screens']
  r['refresh']=[{k:s.get(k) for k in ['startup','refresh_requests','controller_refreshes','panel_refreshes','theme','theme_trace','activity_observed']} for s in screens]
 return r
def diff(a,b):
 x=[k for k in a if k not in ('timing','heap','forwarder_notes') and a[k]!=b.get(k)]
 if len(a['timing'])!=len(b['timing']) or any(abs(x-y)>2 for x,y in zip(a['timing'],b['timing'])):x.append('duration')
 for r in a,b:
  if not r.get('trace_complete',True):x.append('unfinished-wire')
  if 'details' in r and any(r[k]!=r['expected_'+k] for k in ('details','confirm')):x.append('loopback-count')
 return sorted(set(x))
def ranges(pairs):
 A=[p[0]['heap'] for p in pairs]; B=[p[1]['heap'] for p in pairs if len(p)==2]
 for j in range(len(A[0])):
  assert len({p[j][0] for p in A+B})==1
  for k,metric in enumerate(['free','minimum','largest'],1):
   a=[p[j][k] for p in A];b=[p[j][k] for p in B]
   y=[v for v in b]
   if min(y)>max(a) or max(y)<min(a):yield [j,A[0][j][0],metric,a,b,min(y)-max(a) if min(y)>max(a) else max(y)-min(a)]
