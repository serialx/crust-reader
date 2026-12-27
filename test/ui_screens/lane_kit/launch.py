import json,csv,copy,sys,os,re,subprocess,concurrent.futures,hashlib,time
from pathlib import Path
D=Path(__file__).parent
sys.path[:0]=['test/ui_screens',str(D/'B/E')]
from capture import steps_for,records,activity_at
from fixtures import prepare
from paired import panel,digest,sha
from fat35 import files35
import fault
K=D.parent/'keep'
ID=json.load(open(D.parent/'emu/emulator-identity.json'))
suite=json.load(open('test/ui_screens/screens.json'))
groups={g['id']:g for g in suite['groups']}
expected=list(csv.DictReader(open(D/'inputs/handoff-35-final-fixed.tsv'),delimiter='\t'))
heads={}
for r in csv.DictReader(open(D/'inputs/handoff-35-final-heap.tsv'),delimiter='\t'):heads.setdefault(r['case'],[]).append(r['mark'])
def spec(name):
 board,orient,dark,k=name.split('-',3)
 def start(origin,n=999):
  g=copy.deepcopy(groups[origin])
  g['screens']=g['screens'][:n]
  return g
 keys={'c':'confirm','u':'up','d':'down','b':'back','l':'left','r':'right','h':'confirm:1200','t':'down:80','w':'down:1600'}
 def add(*items):
  for moves in items:
   i=len(g['screens'])
   g['screens'].append(dict(steps=[('press:'+keys[x]) if x in keys else 'wait:'+x for x in moves],id=heads[name][i],activity='observed'))
 if k.startswith('back-'):g=start(k[5:]);add('b8')
 elif k=='file-cancel':g=start('files');add('b')
 elif k=='fontlib':g=start('library')
 elif k=='fontlib-delete':g=start('library-actions')
 elif k=='fontlib-warm':g=start('library',1);add('b','c','b')
 elif k=='wf-cancel':g=start('wifi',1);add('b6')
 elif k=='wf-connected':
  g=start('fixture-wifi-save',4);g['screens'][3]['steps'].pop(0);add('c5','b6')
 elif k=='wf-warm':g=start('wifi',2);add('b','c','b')
 elif k=='prompt':g=start('plugins',3);add('r','l','b')
 elif k in ('remove','uninstall'):
  g=start('plugin-readme');add(*(['r','c']if k=='remove' else ['c']))
 elif k=='settings-tap':g=start('wifi-hold',1);add('t','t','u')
 elif k in ('transfer-populated','transfer-tap'):
  g=start('transfer',1);g['fault']='wifi-scan'
  g['screens'].append(dict(id='wifi-list',activity='WifiSelection',steps=['press:confirm','mark:scan-started','wait-log:Wi-Fi bands=','wait-log:Wi-Fi bands=']))
  add(*(['t','w'] if k=='transfer-populated' else ['t','t','u']))
 elif k in ('transfer-save','transfer-forget'):
  g=start('fixture-wifi-'+k.split('-')[1]);g['screens'][0]['steps']=['press:down','press:down','press:confirm','press:confirm','wait:5']
 elif k=='lang':g=start('general',4);add('dc','c','uc','bbb')
 elif k=='layout':g=start('general',6);add('c','dc','b','c','dc','b','b','dddddc','ddc','c')
 elif k.startswith('remap'):
  g=start('controls',2);add('b','c','l','r','cc')
  add(*(['u'] if k=='remap-reset' else ['b','d']))
 elif k=='sections':
  g=start('general',2)
  for j in range(6):add('dc' if j else 'c','b')
  add('b')
 elif k=='bt-full':g=start('bluetooth');add('b','b','b','b')
 elif k=='fac-nested':g=start('display');add('b','c','dc','b','b')
 elif k=='timeout':g=start('display');add('d','d','d','d','b','c','b','b','b')
 elif k in ('gestures','invalid'):
  g=start('fixture-settings-home-button',1)
  if k=='invalid':g.setdefault('settings',{}).update(homeButtonTapAction=255,homeButtonDoubleTapAction=254,homeButtonLongPressAction=253)
  for i in range(3):
   add('c','db','cdc')
   if i<2:add('d')
 elif k=='preview':
  g=start('status-cache',1);add('c','dc','dcdb','cdc','dcdc','dcdc','dc','dcdc')
  if board=='x3':add('dc')
  add('b','c')
 elif k in ('arabic','russian'):
  g=start('reader',0);g['screens']=start('general',4)['screens'];add('d' if k=='arabic' else 'u'*7,'c','c','b','b','b5','dc','c5')
 elif k=='about':g=start('general');add('dddu','c','b','c')
 else:g=start(k)
 return g
def case(r):
 name=r['case'];board,orient,dark,k=name.split('-',3)
 g=spec(name)
 if k in ('back-reader-sync','fontlib','fontlib-delete','fontlib-warm','arabic','russian'):g['fault']='sl3-clock'
 root=D/os.getenv('LAUNCH','launch')/name
 if (root/'pair.json').exists():return
 root.mkdir(parents=True)
 assets=prepare(root,g.get('fixture','empty'))
 cfg={'settings.json':dict(suite['settings'],orientation=0,screenInverted=int(dark[-1])),'state.json':{'showBootScreen':True},**g.get('config_files',{})}
 cfg['settings.json'].update(g.get('settings',{}))
 for key,v in cfg.items():
  p=root/key;p.write_text(json.dumps(v,indent=2)+'\n');assets.append((p,'/.crosspoint'))
 steps=[]
 for x in steps_for(g,board):
  steps.append(x)
  if x.startswith('mark:after-'):steps.append('heap:'+x[11:])
 if k in ('sd-error','crash'):steps.extend(['wait:5','wait-quiet:2'])
 (root/'steps').write_text('\n'.join(steps)+'\n')
 pair=[]
 for side,repo in [('old',D/'ref'),('new',Path.cwd())]:
  if 'REFONLY' in os.environ and side=='new':continue
  build=D/'retained'/('ref-ui' if repo==D/'ref' else 'ui')
  q=root/side;q.mkdir()
  cmd=[ID['cli'],'run',str(build),'--machine',board,'--qemu',str(Path(ID['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:00','--input-quiet',str(g.get('input_quiet_ms',200)),'--timeout','90','--out',str(q/'run'),'--script',str(root/'steps'),'--qemu-arg=-plugin',f"--qemu-arg={ID['wire_plugin']},out={q}/wire.txt",'--qemu-arg=-D','--qemu-arg='+str(q/'panel.trace'),'--qemu-arg=-trace','--qemu-arg=uc8279_refresh']
  if k=='preview':
   # Anchor the RTC to elapsed monotonic seconds instead of accelerated
   # guest time. Reject a slow run before accepting a different minute.
   cmd[cmd.index('--rtc')+1]='now'
   cmd+=['--qemu-arg=-rtc','--qemu-arg=base=2026-01-01T09:00:00,clock=rt']
  if g.get('boot'):cmd+=['--settle','0','--panel-idle','0']
  for p,target in assets:cmd+=['--put',str(p)+'='+target]
  with open(q/'stdout','w') as out,open(q/'stderr','w') as err:
   started=time.monotonic()
   if g.get('fault'):rc=fault.run_with_breakpoint(cmd,build,q,out,err,K/'gdb-wrapper',g['fault'])
   else:rc=subprocess.run(cmd,stdout=out,stderr=err).returncode
  assert not rc,q
  if k=='preview' and time.monotonic()-started>=59:
   raise ValueError('Preview exceeded its fixed RTC minute')
  logs=records(q/'run/console.jsonl');ev=records(q/'run/run.jsonl')
  shots=[(e['name'],e['pixels_sha256'],activity_at(logs,e['t']))for e in ev if e.get('step')=='shot']
  assert len(shots)==int(r['pictures']),name
  heap=[(e['name'],e['free'],e['min_free'],e['largest'])for e in ev if e.get('step')=='heap']
  assert len(heap)==len(shots) and all(e.get('ok')!=False for e in ev)
  bus=panel(q)
  pair.append(dict(shots=shots,heap=heap,wire=digest(bus),intervals=len(bus)-1,files={n:sha(d)for n,d,_ in files35(q)}))
 (root/'pair.json').write_text(json.dumps(pair))
 if len(pair)>1: print(name,[key for key in pair[0] if key!='heap' and pair[0][key]!=pair[1][key]],flush=True)
import slots,fixture_ext
fixture_ext.extend(dict(groups=[groups['sleep-custom-image'],dict(groups['sleep-custom-image'],id='sl3-alpha')]))
def job(r):
 try:
  with slots.slot():case(r)
 except Exception as e:print('ERR',r['case'],repr(e),flush=True)
if __name__=='__main__':
 while os.getenv('EARLY37')!='1' and (D/'launch-in-progress').exists():time.sleep(5)
 rows=[r for r in expected if (r['group'] not in ('heap-suite','heap-local') or r['case'].endswith(('-sd-error','-crash'))) and (len(sys.argv)==1 or r['case'] in sys.argv[1:])]
 if os.getenv('DRY'):
  for r in rows:
   try:
    g=spec(r['case']);assert len(g['screens'])==int(r['pictures']),(len(g['screens']),r['pictures'])
   except Exception as e:print(r['case'],repr(e))
 else:
  with concurrent.futures.ThreadPoolExecutor(3) as pool:list(pool.map(job,rows))
