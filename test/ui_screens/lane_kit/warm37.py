from pathlib import Path
import sys,os,time
d=Path(__file__).parent
s=(d/'warm.py').read_text()
s=s[:s.index('with concurrent.futures.ThreadPoolExecutor')]
exec(s)
for k in ('image-png','jpeg','wifi-forget-cancel'):
 for board in ('x3','x4'):
  for dark in (0,1):
   name=f'{board}-o0-d{dark}-{k}'
   if len(sys.argv)>1 and name not in sys.argv[1:]:continue
   row=dict(case=name,pictures=6 if k=='wifi-forget-cancel'else 4)
   if k=='wifi-forget-cancel' and os.getenv('LOCKED')!='1':
    subprocess.run([sys.executable,d/'solo36.py',sys.executable,'-Bu',d/'warm37.py',name],check=True)
   else:
    with slots.slot():l.case(row)
