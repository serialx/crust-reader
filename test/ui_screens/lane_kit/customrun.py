from launch import *
import slots
for name in ['crash','message','qr']:
 for mode in [7,8]:
  for machine in ['x3','x4']:
   for dark in (0,1):
    label=f'{machine}-{dark}-{name}-{mode}'
    root=D/os.environ['DEST']/label
    if (root/'pair.json').exists():continue
    if len(sys.argv)>1 and label not in sys.argv[1:]:continue
    root.mkdir(parents=True,exist_ok=True)
    assets=prepare(root,'reader' if name=='qr' else 'empty')
    if mode==7:
     from fixtures import bitmap
     bitmap(root/'sleep-overlay.bmp',overlay=True)
     assets.append((root/'sleep-overlay.bmp','/'))
    cfg={'settings.json':dict(suite['settings'],screenInverted=dark,orientation=0,sleepScreen=mode),'state.json':dict(showBootScreen=True)}
    if name=='qr':cfg['settings.json']['dictionaryName']='Oracle'
    if name!='qr':cfg['integ38-'+name+'.json']={}
    for k,v in cfg.items():
     (root/k).write_text(json.dumps(v)+'\n');assets.append((root/k,'/.crosspoint'))
    steps=steps_for(groups['qr'],machine) if name=='qr' else ['wait-log:Entering activity: '+('FullScreenMessage' if name=='message' else 'Crash'),'wait:6','wait-quiet:2','shot:entry']
    steps+=['heap:entry','press:power:1600','wait-log:Entering deep sleep','wait-quiet:1','shot:asleep','heap:asleep']
    (root/'steps').write_text('\n'.join(steps)+'\n')
    result=[]
    with slots.slot():
     for side in ['parent','candidate'][:1 if 'REFONLY' in os.environ else 2]:
      q=root/side;q.mkdir()
      build=D/'B/W'/side/'.pio/build/ui_oracle'
      cmd=[ID['cli'],'run',str(build),'--machine',machine,'--qemu',str(Path(ID['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:00','--timeout','75','--out',str(q/'run'),'--script',str(root/'steps'),'--qemu-arg=-plugin',f"--qemu-arg={ID['wire_plugin']},out={q}/wire.txt"]
      for p,target in assets:cmd+=['--put',str(p)+'='+target]
      with open(q/'stdout','w') as out,open(q/'stderr','w') as err:
       rc=fault.run_with_breakpoint(cmd,build,q,out,err,K/'gdb-wrapper','sl3-clock')
      if rc:print('ERR',label,side,flush=True);break
      ev=records(q/'run/run.jsonl');logs=records(q/'run/console.jsonl')
      shots=[(e['name'],e['pixels_sha256'],activity_at(logs,e['t']))for e in ev if e.get('step')=='shot']
      heap=[(e['name'],e['free'],e['min_free'],e['largest'])for e in ev if e.get('step')=='heap']
      bus=panel(q)
      assert shots[0][2]=={'crash':'Crash','message':'FullScreenMessage','qr':'QrDisplay'}[name] and shots[-1][2]=='Sleep',shots
      result.append(dict(shots=shots,heap=heap,wire=digest(bus),intervals=len(bus)-1,files={n:sha(v)for n,v,_ in files35(q)}))
    if len(result)==(1 if 'REFONLY' in os.environ else 2):
     (root/'pair.json').write_text(json.dumps(result))
     print(label,[r[2] for r in shots],[k for k in result[0] if result[0][k]!=result[-1][k]],flush=True)
