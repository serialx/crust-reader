"""Run from the repository with parent, unit, emulator identity, and new output directory. Optional list of case-board-dN names."""
import csv, fcntl, hashlib, json, sys
from pathlib import Path
sys.path[:0]=['test/ui_screens','test/panel_reference']
import opds_download as opds, capture, reference
before,after,identity,out=[Path(p).resolve() for p in sys.argv[1:5]]
identity=json.loads(identity.read_text())
for key in ('cli','qemu','wire_plugin'):
    assert capture.sha(identity[key])==identity[key+'_sha256']
import search
gdb=Path(__file__).resolve().with_name('gdb')
original=opds.fault.run_with_breakpoint
def with_wire(cmd,build,root,*args,**kwargs):
    cmd.extend(['--qemu-arg=-plugin',f"--qemu-arg={identity['wire_plugin']},out={root}/wire"])
    return original(cmd,build,root,*args,**kwargs)
opds.fault.run_with_breakpoint=with_wire
out.mkdir()
assert __import__('os').environ['LOCKED']=='1'
assert sys.argv[5]=="--port"; port=int(sys.argv[6]); cases=sys.argv[7:]
repeat=bool(cases) and cases[0]=='--repeat'
if repeat: cases=cases[1:]
if cases and cases[0].startswith('cancel-'):
    nat=open('/tmp/crust/integ39/opds-nat.lock','a+')
    fcntl.flock(nat,fcntl.LOCK_EX)
pairs=[("parent",before)] if "REFONLY" in __import__("os").environ else [("parent",before),("unit",after)]
if repeat: pairs=[('p1',before),('p2',before),('p3',before),('unit',after)]
def table(name,columns):
    f=(out/name).open('w',buffering=1)
    w=csv.writer(f,delimiter='\t',lineterminator='\n')
    w.writerow(columns.split())
    return w.writerow
panel=table('panel.tsv','case build details confirm expected_details expected_confirm triggers wire_digest shots_digest')
heap=table('heap.tsv','case build step free min largest')
shots=table('shots.tsv','case build step pixels')
for case in ('search',*opds.CASES):
    for board in ('x3','x4'):
        for dark in (0,1):
            name=f'{case}-{board}-d{dark}'
            if cases and name not in cases: continue
            reference_counts=opds.CASES.get(case)
            for label,build in pairs:
                root=out/label/name
                print(name,label,flush=True)
                counts=opds.run(build,identity,root,board,dark,case,gdb,port)
                rows=capture.records(root/'run/run.jsonl')
                pixels=[]
                for r in rows:
                    if r.get('step')=='heap':
                        assert not any(h['corrupt'] for h in r['heaps'])
                        heap([name,label,r['name'],r['free'],r['min_free'],r['largest']])
                    if r.get('step')=='shot':
                        pixels.append(r['pixels_sha256'])
                        shots([name,label,r['name'],pixels[-1]])
                assert len(pixels)==4
                frames,_,triggers=reference.wire(root/'wire',0x12 if board=='x3' else 0x20)
                digest=lambda items:hashlib.sha256('\n'.join(items).encode()).hexdigest()
                if reference_counts is None: reference_counts=counts
                panel([name,label,*counts,*reference_counts,triggers,digest(frames),digest(pixels)])
