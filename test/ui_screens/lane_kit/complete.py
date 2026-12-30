from launch import *
if __package__:
 from .settled import check_login
else:
 from settled import check_login
import threading,http.server,os
base='http://10.0.2.2:18736/'
hub=base+'h'*(len('https://pluginhub.crosspointreader.com/')-len(base)-1)+'/'
class Server(http.server.BaseHTTPRequestHandler):
 def log_message(self,*args):pass
 def do_POST(self):
  self.rfile.read(int(self.headers.get('Content-Length',0)));self.do_GET()
 def do_GET(self):
  if self.path.split('?')[0].endswith('/poll'):
   self.server.ready_at_poll=(self.server.run/'heaps/sign-in.json').is_file()
  calls.append(self.path)
  data={'manifest.json':{'title':'Local Sample','description':'Local sample bundle'},'plugin.js':'// Local fixture','README.md':'Local fixture','device.json':doc,'login':{'interval':20,'user_code':'USER','device_code':'demo','verification_uri':'http://10.0.2.2:18736/link'},'poll':{'access_token':'demo'},'feed':[dict(title='Test Book',id='sample',version='1',description='Offline example',base=base+'bundle/',files=['manifest.json','plugin.js','README.md'])]}.get(self.path.split('?')[0].split('/')[-1])
  code=200 if data!=None else 404
  if self.path=='/feed?token=':code=401
  raw=(data if isinstance(data,str)else json.dumps(data)).encode()
  self.send_response(code);self.send_header('Content-Length',str(len(raw)));self.send_header('Content-Type','application/json');self.end_headers();self.wfile.write(raw)
def run(board,pol,k,q,build):
 global calls,doc
 q.mkdir(parents=True);calls=[]
 doc=dict(title='Oracle Books',browse=dict(url=base+'feed',fields=dict(title='title',id='id',version='version')),download=dict(dest_dir='packages',bundle=dict(base='base',files='files',subdir='{id}')))
 if k=='login':
  doc['browse']['url']+='?token={token}'
  doc.update(token=dict(file='token.json'),config=dict(file='config.json'),auth=dict(request=dict(url=base+'login',body='demo=1'),poll=dict(url=base+'poll',body='code={device_code}')))
 cfg={'settings.json':dict(suite['settings'],orientation=0,clockHasBeenSynced=1,screenInverted=pol,pluginsEnabled=1),'state.json':{'showBootScreen':True}}
 assets=[]
 for n,v in cfg.items():
  f=q/n;f.write_text(json.dumps(v));assets.append((f,'/.crosspoint'))
 if k!='hub':
  assets+=prepare(q,'plugin')
  folder=assets[-1][0]
  (folder/'device.json').write_text(json.dumps(doc));(folder/'config.json').write_text('{}')
 seq=['ready']
 def at(mark,*steps):
  seq.extend([*steps,'wait-quiet:2','shot:'+mark,'heap:'+mark])
 down='press:down';ok='press:confirm';back='press:back'
 if k=='hub':at('plugins-home')
 at('plugin-catalog',down,down,ok)
 if k=='hub':at('install',ok)
 else:seq.append(down)
 if k=='loopremove':
  at('remove','press:confirm:1200');at('gone','press:right',ok)
 else:
  at('network',ok,'mark:scan-started','wait-log:Wi-Fi bands=','wait-log:Wi-Fi bands=')
  at('joined',ok,'wait:3' if k=='login' else 'wait:10')
  if k=='hub':at('home-return',back,'wait:4')
  else:
   if k=='login':
    server.run=q/'run'
    server.ready_at_poll=False
    # The challenge and feed each replace the busy screen with a catalog transfer.
    catalog='wait-log:PluginCatalog bands='
    at('sign-in',ok,catalog,catalog)
    at('signed-in',catalog,catalog)
   at('details',ok,'wait-log:Details bands=','wait:3');at('installed',ok,'wait:8')
 (q/'steps').write_text('\n'.join(seq)+'\n')
 cmd=[ID['cli'],'run',str(build),'--machine',board,'--qemu',str(Path(ID['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:00','--input-quiet','200','--timeout','90','--out',str(q/'run'),'--script',str(q/'steps'),'--qemu-arg=-plugin',f"--qemu-arg={ID['wire_plugin']},out={q}/wire.txt",'--wifi']
 if k=='login':cmd.append('--trace')
 for p,target in assets:cmd+=['--put',str(p)+'='+target]
 with open(q/'stdout','w')as out,open(q/'stderr','w')as err:
  if k!='loopremove':rc=fault.run_with_breakpoint(cmd,build,q,out,err,K/'gdb-wrapper','wifi-scan')
  else:rc=subprocess.run(cmd,stdout=out,stderr=err).returncode
 assert not rc,q
 logs=records(q/'run/console.jsonl');ev=records(q/'run/run.jsonl')
 shots=[(e['name'],e['pixels_sha256'],activity_at(logs,e['t']))for e in ev if e.get('step')=='shot']
 if k=='login':
  check_login(q/'run',ev,calls,server.ready_at_poll)
  if any(a!='PluginCatalog' for name,_,a in shots if name in ('sign-in','signed-in')):
   raise ValueError('Login did not reach the catalog')
 bus=panel(q)
 files={n:sha(d) for n,d,_ in files35(q)}
 print(q.name,k,calls,[s[2]for s in shots],list(files),flush=True)
 return dict(calls=calls,shots=shots,files=files,wire=digest(bus))
if __name__=='__main__':
 server=http.server.HTTPServer(('127.0.0.1',18736),Server)
 threading.Thread(target=server.serve_forever,daemon=True).start()
 for board in ('x3','x4'):
  for pol in (0,1):
   for k in ['login']:
    name=f'{board}-o0-d{pol}-{k}'
    if len(sys.argv)>2 and name not in sys.argv[2:]:continue
    root=D/sys.argv[1]/name
    pair=[run(board,pol,k,root/s,D/'clock'/s/'loop' if k=='hub' else D/'retained'/('ref-ui' if repo==D/'ref' else 'ui'))for s,repo in [('before',D/'ref'),('after',Path.cwd())] if s=='before' or 'REFONLY' not in os.environ]
    (root/'pair.json').write_text(json.dumps(pair))
