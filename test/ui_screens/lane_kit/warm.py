import launch as l
from launch import *
import tarfile
def spec(name):
 k=name.split('-',3)[-1]
 g=copy.deepcopy(groups['image-png' if k=='jpeg' else k])
 def at(label,*steps):
  g['screens'].append(dict(id=label,activity='observe',steps=list(steps)))
 b,c='press:back','press:confirm'
 if k=='wifi-forget-cancel':
  at('warm-prompt','press:left');at('warm-cancel',c,'wait:5');at('return',b,'wait:6',b,b)
 else:
  if k=='jpeg':g['fixture']='jpeg'
  at('files',b);at('warm',c);at('return',b,'wait:2',b)
 return g
def setup(root,kind):
 if kind!='jpeg':return prepare(root,kind)
 files=prepare(root,'image-png')
 f=root/'assets/pattern.png'
 with tarfile.open('test/image_golden/corpus.tar.gz') as t:f.with_suffix('.jpg').write_bytes(t.extractfile('epub-0c85c13d85425f37.jpg').read())
 return [(f.with_suffix('.jpg') if a==f else a,b) for a,b in files]
l.spec=spec;l.prepare=setup
with concurrent.futures.ThreadPoolExecutor(4)as pool:list(pool.map(l.job,[dict(case=f'{board}-o0-d{dark}-{k}',pictures=6 if k=='wifi-forget-cancel' else 4)for board in ('x3','x4')for dark in (0,1)for k in ('image-png','jpeg','wifi-forget-cancel')]))
