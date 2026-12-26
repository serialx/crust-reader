"""Run the original wake group with replay.py's extra SD observer."""
from wake35 import *
orig=subprocess.Popen
def observed(args,*a,**kw):
 if isinstance(args,list) and args[:2]==[cmd['cli'],'run']:
  args.extend(['--qemu-arg=-trace','--qemu-arg=sdbus_command','--qemu-arg=-trace','--qemu-arg=ssi_sd_latency'])
 return orig(args,*a,**kw)
subprocess.Popen=observed
b,p,k=sys.argv[1].split('-',2)
run((b,int(p),k))
