import fcntl,os,time,contextlib,threading
@contextlib.contextmanager
def slot():
 if os.getenv('LOCKED')=='1':
  yield
  return
 with open('/tmp/crust/integ39/round-robin','a+') as q:
  fcntl.flock(q,fcntl.LOCK_EX)
  n=q.tell()%3+1
  q.write('x')
 with open('/tmp/crust/emulator.slot'+str(n),'a')as f:
  fcntl.flock(f,fcntl.LOCK_EX)
  yield
