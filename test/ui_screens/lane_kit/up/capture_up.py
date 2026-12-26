import sys,json,fcntl,subprocess as sp,os
from pathlib import Path
sys.path.insert(0,'test/ui_screens')
from capture import steps_for,summarize
d=Path(os.environ['D'])
base=Path('/tmp/crust/emu/qemu')
s=json.load(open('test/ui_screens/screens.json'))
groups=[g for g in s['groups'] if g['id'].startswith('fixture-upd-') or g['id'] in ('status-cache','firmware-error','ota','general','font-download')]
from copy import deepcopy
for base_id in ('firmware-error','status-cache','ota','font-download'):
 g=deepcopy(next(g for g in groups if g['id']==base_id))
 g['id']+='-cancel'
 g['screens']=g['screens'][:3 if base_id=='status-cache' else 1]
 g['screens'].append(dict(id='after-cancel',steps=['press:back','wait:5'],activity='Home' if base_id in ('ota','font-download') else 'Settings'))
 groups.append(g)
groups.append(dict(id='recovery',fixture='firmware',input_quiet_ms=0,screens=[
 dict(id='recovery-picker',steps=['wait:4'],activity='FileBrowser'),
 dict(id='recovery-invalid',steps=['press:confirm'],activity='SdFirmwareUpdate'),
 dict(id='recovery-return',steps=['press:back'],activity='FileBrowser')]))
# Fixed inputs only. UP_SOLO requests both slots for attribution.
for kind in ('firmware-error','status-cache'):
 g=deepcopy(next(g for g in groups if g['id']==kind+'-cancel'))
 g['id']=kind+'-repeat'
 g['screens'] += [dict(id='warm-entry',activity='FileBrowser' if kind=='firmware-error' else 'ClearCache',steps=['press:confirm']),dict(id='warm-return',activity='Settings',steps=['press:back'])]
 groups.append(g)
sys.path.insert(0,str(d.parent))
import slots
for machine in os.environ.get('UP_BOARDS','x3 x4').split():
 for pol in (0,1):
  for g in groups:
   name=f'{machine}-{pol}-{g["id"]}'
   case=d/sys.argv[2]/name
   if (case/'result.json').exists():continue
   if len(sys.argv)>3 and name not in sys.argv[3:]:continue
   case.mkdir(parents=True,exist_ok=True)
   steps=[]
   for x in steps_for(g,machine):
    if g["id"]=="recovery" and x=="ready":steps.extend(["press:up:1100","ready"]);continue
    steps.append(x)
    if x.startswith('shot:'):steps.append('heap:'+x[5:])
   (case/'steps').write_text('\n'.join(steps)+'\n')
   cmd=[base/'bin/eink-qemu','run',Path(sys.argv[1]).resolve(),'--machine',machine,'--qemu',base/'bin','--sleep','off','--rtc','2026-01-01T09:00:00','--input-quiet',str(g.get('input_quiet_ms',200)),'--timeout','90','--out',case/'run','--script',case/'steps','--qemu-arg=-trace','--qemu-arg=uc8279_refresh','--qemu-arg=-D','--qemu-arg='+str(case/'panel.trace'),'--qemu-arg=-plugin',f'--qemu-arg={base}/plugins/wire.so,out={case}/wire']
   for k,v in {'settings.json':dict(s['settings'],orientation=0,screenInverted=pol,**g.get('settings',{})),'state.json':{'showBootScreen':True},**g.get('config_files',{})}.items():
    (case/k).write_text(json.dumps(v,indent=2)+'\n')
    cmd+=['--put',f'{case/k}=/.crosspoint']
   from fixtures import prepare
   for p,target in prepare(case,g.get('fixture','empty')):cmd+=['--put',f'{p}={target}']
   print(name,flush=True)
   with slots.slot(),open(case/'out','w') as out:
    if sp.run(cmd,stdout=out,stderr=sp.STDOUT).returncode:print('failed',name);continue
   data=summarize(case/'run',g,machine)
   (case/'result.json').write_text(json.dumps(data))
