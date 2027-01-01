from launch import *
import argparse,csv,os
if __package__:
 from .settled import settle_tls
else:
 from settled import settle_tls
import threading,socket,time,http.client,base64,hashlib,json
def connect(port=19080):
 return socket.create_connection(('127.0.0.1',port),timeout=8)
def request(method,path,data=b'',extra='',chunk=False,split=False,*,on_reset=None):
 length='Transfer-Encoding: chunked\r\n' if chunk else f'Content-Length: {len(data)}\r\n'
 hdr=f'{method} {path} HTTP/1.1\r\nHost: 10.0.2.15\r\nConnection: close\r\n{extra}{length}\r\n'.encode()
 def send():
  s=connect()
  try:
   if split:s.sendall(hdr[:8]);time.sleep(.01)
   s.sendall((hdr[8:] if split else hdr)+(b'3\r\nabc\r\n0\r\n\r\n' if chunk else data))
   # Leave the first byte for HTTPResponse. EOF and all parsing errors
   # (including RemoteDisconnected, a ConnectionResetError) stay fatal.
   if on_reset:s.recv(1,socket.MSG_PEEK)
   return s
  except BaseException:
   s.close()
   raise
 try:s=send()
 except (ConnectionResetError,BrokenPipeError):
  if not on_reset:raise
  on_reset()
  time.sleep(.05)  # Let the forwarder drain its one-entry queue before the only repeat.
  s=send()
 with s:
  res=http.client.HTTPResponse(s);res.begin();raw=res.read()
  if path=='/api/status':
   v=json.loads(raw)
   raw=json.dumps({k:w for k,w in v.items() if k not in ('rssi','freeHeap','uptime')},sort_keys=True).encode()
  return (method,path,res.status,len(raw),hashlib.sha256(raw).hexdigest())
def after_short_put(q,name,held,notes):
 def repeated():
  note=f'web/{name} GET /incomplete.txt: forwarder reset, repeated'
  notes.append(note)
  with (q/'client.log').open('a') as log:print(note,file=log)
  print(note,flush=True)
 return request('GET','/incomplete.txt',split=not held,on_reset=repeated if held else None)
def ws():
 s=connect(19081)
 s.sendall(b'GET / HTTP/1.1\r\nHost: 10.0.2.15:81\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: MDEyMzQ1Njc4OWFiY2RlZg==\r\nSec-WebSocket-Version: 13\r\n\r\n')
 try:head=s.recv(512).split(b'\r\n')[0]
 except (ConnectionResetError,socket.timeout):head=b''
 return s,head.decode(errors='replace')
def test(q,mode,board,build,split,chunk):
 q.mkdir(parents=True)
 run=q/'run'
 def control(action,*steps):
  with open(q/'client.log','a') as f:subprocess.run([ID['cli'],action,'--session',str(run),*steps],stdout=f,stderr=f,timeout=35,check=True)
 def do(*steps):control('do',*steps)
 cfg={'settings.json':dict(suite['settings'],orientation=0,clockHasBeenSynced=1,screenInverted=0,sleepTimeoutMinutes=30),'state.json':{'showBootScreen':True}}
 cmd=[ID['cli'],'run',str(build),'--machine',board,'--qemu',str(Path(ID['qemu']).parent),'--sleep','off','--rtc','2026-01-01T09:00:00','--input-quiet','200','--timeout','50','--out',str(run),'--script',str(q/'steps'),'--qemu-arg=-plugin',f"--qemu-arg={ID['wire_plugin']},out={q}/wire.txt",'--wifi','--hold','--hold-timeout','85']
 cmd.append('--trace')
 for n,v in cfg.items():
  p=q/n;p.write_text(json.dumps(v));cmd+=['--put',str(p)+'=/.crosspoint']
 down='press:down';ok='press:confirm'
 seq=['ready',down,down,ok]+([down] if mode=='calibre' else [])+[ok,'mark:scan-started','wait-log:Wi-Fi bands=','wait-log:Wi-Fi bands=','wait-quiet:2','shot:wifi',ok,'wait:8','wait-quiet:2','shot:server','heap:server']
 (q/'steps').write_text('\n'.join(seq)+'\n')
 env=dict(os.environ,X4NET='-nic user,model=esp32_wifi,hostfwd=tcp:127.0.0.1:19080-:80,hostfwd=tcp:127.0.0.1:19081-:81,hostfwd=udp:127.0.0.1:19134-:8134')
 rows=[];notes=[]
 with open(q/'stdout','w')as out,open(q/'stderr','w')as err,concurrent.futures.ThreadPoolExecutor(1)as pool:
  worker=pool.submit(fault.run_with_breakpoint,cmd,build,q,out,err,K/'gdb-wrapper','wifi-scan',env=env)
  try:
   for _ in range(18000):
    if worker.done():raise RuntimeError(worker.result())
    if b'heap:server' in (q/'stdout').read_bytes():break
    time.sleep(.1)
   else:raise RuntimeError('server timeout')
   time.sleep(.2)
   with socket.socket(type=socket.SOCK_DGRAM)as udp:
    udp.settimeout(2);udp.sendto(b'hello',('127.0.0.1',19134))
    try:rows.append(['udp',udp.recv(100).decode()])
    except socket.timeout:rows.append(['udp','timeout'])
   def req(*args,**kw):
    rows.append(request(*args,split=split,**kw))
    (q/'replies.json').write_text(json.dumps(rows))
   req('GET','/api/status')
   with connect() as tls:tls.sendall(b'\x16\x03\x01\x00\x01\x00')
   settle_tls(run,do)
   req('GET','/api/status');do('heap:retry')
   clients=[]
   for i in range(3):
    s,h=ws();rows.append(['ws',h]);clients.append(s)
    if i<2:do('heap:ws'+str(i))
   for s in clients:s.close()
   for path in ('/api/files','/api/settings','/api/fonts','/download?path=/absent.txt','/unknown.txt'):req('GET',path)
   req('OPTIONS','/');req('PROPFIND','/',extra='Depth: 0\r\n')
   req('MKCOL','/fixture')
   req('PUT','/fixture/note.txt',b'public text')
   req('GET','/fixture/note.txt')
   req('PROPFIND','/fixture/',extra='Depth: 1\r\n')
   req('MOVE','/fixture/note.txt',extra='Destination: /fixture/moved.txt\r\n')
   req('DELETE','/fixture/moved.txt');req('DELETE','/fixture')
   req('POST','/api/settings',b'{"sleepTimeoutMinutes":30}',extra='Content-Type: application/json\r\n')
   req('GET','/api/settings')
   with connect() as abort:abort.sendall(b'PUT /incomplete.txt HTTP/1.1\r\nHost: 10.0.2.15\r\nContent-Length: 8000\r\n\r\nabc')
   rows.append(after_short_put(q,q.parent.name,not split,notes))
   (q/'replies.json').write_text(json.dumps(rows))
   req('PUT','/test.txt',b'x'*65792)
   req('GET','/test.txt');req('DELETE','/test.txt')
   req('GET','/api/files');req('GET','/api/status')
   if chunk:
    for verb,path in [('PUT','/chunk.txt'),('POST','/upload')]:
     req(verb,path,chunk=True);req('GET','/chunk.txt')
   do('wait-quiet:2','shot:after','heap:after','press:back','wait:6','wait-quiet:2','shot:exit','heap:exit')
  finally:
   if not worker.done():control('stop')
  assert worker.result()==0
 ev=records(run/'run.jsonl');logs=records(run/'console.jsonl')
 shots=[(e['name'],e['pixels_sha256'],activity_at(logs,e['t'])) for e in ev if e.get('step')=='shot']
 bus=panel(q)
 return dict(calls=rows,**({'forwarder_notes':notes} if notes else {}),shots=shots,wire=digest(bus),cs=len(bus)-1,files={n:sha(data)for n,data,_ in files35(q)})
def main(argv=None):
 parser=argparse.ArgumentParser(description='Run the staged web cases')
 parser.add_argument('output')
 parser.add_argument('cases',nargs='*')
 reference_only='REFONLY' in os.environ
 parser.add_argument('--sides',type=int,choices=(1,3) if reference_only else (1,2,3,4),
                     default=1 if reference_only else 2,
                     help='one or three references, plus a candidate for even counts')
 args=parser.parse_args(argv)
 sides=['old']
 if args.sides>=3:sides+=['ref2','ref3']
 if args.sides%2==0:sides.append('new')
 with (D/'inputs/handoff-35-final-web.tsv').open() as stream:
  rows=list(csv.DictReader(stream,delimiter='\t'))
 for i,r in enumerate(rows):
  name=r['case']
  if args.cases and name not in args.cases:continue
  b,m,k=name.split('-');root=D/args.output/name
  pair=[]
  for side in sides:
   v=test(root/side,m,b,D/'retained'/('ui' if side=='new' else 'ref-ui'),k.startswith('split'),i<17)
   pair.append(v);print(name,side,[x[2] for x in v['shots']],v['cs'],flush=True)
  (root/'pair.json').write_text(json.dumps(pair))
  if len(pair)>1: print(name,[a for a in pair[0]if a!='forwarder_notes' and pair[0][a]!=pair[1][a]],flush=True)

if __name__=='__main__':main()
