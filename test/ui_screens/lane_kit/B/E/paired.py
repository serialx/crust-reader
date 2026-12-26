"""Usage: paired.py BEFORE AFTER [--save CACHE_ROOT] > comparison.tsv"""
import argparse
import hashlib
import json
from pathlib import Path
import re
import sys
from fixture_ext import final_files

def sha(data): return hashlib.sha256(data).hexdigest()
def load(path):return json.loads(path.read_text())
def lines(path):return [json.loads(line) for line in path.read_text().splitlines() if line]
def digest(rows):return sha(json.dumps(rows,sort_keys=True).encode())
def manifest(root):
    if isinstance(root,dict):return {n:manifest(d)[n] for n,d in root.items()}
    return {r["name"]: r for r in load(root/"manifest.json")['runs'] if r['screens']}
def panel(path):
    wire=(path/'wire.txt').read_text().splitlines()
    assert wire[-1]=='END' and not any(('INVALID' in x or 'INCOMPLETE' in x) for x in wire)
    assert any(re.search(' [0-9]+ [0-9a-f]{64}$',x) for x in wire)
    return [re.sub(r"^RESET [0-9]+$", "RESET", line) for line in wire]
def sd(path):
    # The QEMU SD controller traces whole transactions, in guest order.
    return [re.sub('^.*?(sdbus_command |ssi_sd_latency )',r'\1',x).split(' latency=')[0] for x in
            (path/'panel.trace').read_text().splitlines() if 'sdbus_command ' in x or 'ssi_sd_latency ' in x]
def observed(root,run,cache=None):
    case=(root[run['name']] if isinstance(root,dict) else root)/run['name']
    r=case/'run'
    trace=panel(case)
    bus=sd(case)
    assert bus, case
    images={n:sha(data) for n,data in final_files(case)}
    if cache and run['group'] in ('sleep-custom-image','sl3-epub-cover','sl3-txt-cover','sleep-cover-3'):
        for path,data in final_files(case):
            if path.endswith('.bmp'):
                dest=cache/run['name']/path.removeprefix('/.crosspoint/')
                dest.parent.mkdir(exist_ok=True,parents=True)
                dest.write_bytes(data)
    console=lines(r/'console.jsonl')
    marks=[p['line'].split('[SL3] ',1)[1] for p in console if '[SL3] ' in p['line']]
    activities=[x['line'].split('Entering activity: ',1)[-1] for x in console if 'Entering activity: ' in x['line']]
    heap=[(x['free'],x['min_free'],x['largest']) for x in lines(r/'run.jsonl') if x.get('step')=='heap']
    assert len(heap)==2 and activities[-1]=='Sleep', (case,heap,activities)
    if run['group'] in ['sl3-sd','sl3-oom']:
        gdb=(case/'gdb.log').read_text()
        assert 'SL3 injected' in gdb
        assert ('"/sleep.bmp"' if run['group']=='sl3-sd' else 'heap_caps_malloc') in gdb
    fields={'wire': trace, 'sd': bus, 'files': images, 'phase':marks, 'activities':activities,
            'frames':[x['pixels_sha256'] for x in load(r/'frames.json')],
            'refresh':[[s[k] for k in ('refresh_requests','controller_refreshes','panel_refreshes','png_sha256')] for s in run['screens']]}
    return fields,[str(i) for hs in heap for i in hs]
def compare(a,b,save=None):
    left=manifest(a)
    right=manifest(b)
    assert left and left.keys()==right.keys(),left.keys()^right.keys()
    measurements=[s+'_'+h+'_'+k for s in ['before','after'] for h in ['entry','last'] for k in ['free','min','largest']]
    print('case','differences','wire_CS','sd_ops','frames','wire_digest','sd_digest','file_digests','refresh','phase','activities',*measurements,sep='\t')
    errors=0
    for name,run in sorted(left.items()):
        l,h1=observed(a,run,save/'parent' if save else None)
        r,h2=observed(b,right[name],save/'candidate' if save else None)
        diffs=[key for key in l if l[key]!=r[key]]
        if any(run[k]!=right[name][k] for k in ['script_sha256','input_sha256','contract']):diffs.append('input')
        if diffs:
            errors+=1
            for key in diffs:
                if key not in l:continue
                if isinstance(l[key],list):
                    i=next((i for i,(x,y) in enumerate(zip(l[key],r[key])) if x!=y),min(len(l[key]),len(r[key])))
                    print(name,key,i,str(l[key][i:i+1])[:200],str(r[key][i:i+1])[:200],file=sys.stderr)
                else:print(name,key,l[key],r[key],file=sys.stderr)
        print(name,','.join(diffs) or 'equal',len(l['wire'])-1,len(l['sd']),len(l['frames']),
              digest(l['wire']),digest(l['sd']),json.dumps(l['files']),l['refresh'],digest(l['phase']),' > '.join(l['activities']),*h1,*h2,sep='\t')
    return errors
if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('a',type=Path)
    p.add_argument('b',type=Path)
    p.add_argument('--save',type=Path)
    a=p.parse_args()
    sys.exit(bool(compare(a.a,a.b,a.save)))
