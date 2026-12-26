from pathlib import Path
import csv,sys,json,itertools
D=Path(__file__).parent; K=D.parent/'keep'; C=Path.cwd()
sys.path[:0]=['test/ui_screens',str(D/'B/E')]
import themes
suite=json.load(open('test/ui_screens/screens.json'))
expanded=(D/'expanded').read_text().split()
def network(g):
 return g.startswith(('wf-','settings-tap','prompt','wifi','fixture-wifi','transfer','calibre','hotspot','ota','font-download','plugins','plugin-','opds','koreader','reader-sync','fixture-opds','fixture-ko','fixture-plugin','fixture-hub','fixture-upd-ota','fixture-upd-font','clock'))
def plan():
 for kind in ('full','exp'):
  for g in themes.variants(suite,None if kind=='full' else range(5)):
   key=g['id']
   if kind=='exp' and key not in expanded:continue
   for m,o,d in itertools.product(g.get('machines',['x3','x4']),range(4 if g.get('rotates') else 1),range(2)):
    yield kind,themes.case_name(g,m,o,d),network(key)
 for r in csv.DictReader(open(D/'inputs/handoff-35-final-fixed.tsv'),delimiter='\t'):
  n=r['case']
  if r['group'] not in ('heap-suite','heap-local') or n.endswith(('-sd-error','-crash')):yield 'launch',n,network(n.split('-',3)[-1].removeprefix('back-'))
 for r in csv.DictReader(open(D/'inputs/handoff-35-final-web.tsv'),delimiter='\t'):yield 'web',r['case'],True
 import opds_download
 for m,d in itertools.product(['x3','x4'],range(2)):
  for k in ['wifi-forget-cancel','jpeg','image-png']:yield 'returns',f'{m}-o0-d{d}-{k}',network(k)
  for k in (D/'B/groups36').read_text().split(): yield 'wake',f'{m}-{d}-{k}',False
  for t,f in [('cold','groups'),('warm','warm')]:
   for k in (D/f'B/E/{f}.txt').read_text().split():yield t,f'{m}-o0-d{d}-{k}',False
  for k in ['boot','recover','sd']:yield 'park',f'{m}-{d}-{k}',False
  for k,v in itertools.product(['crash','message','qr'],[7,8]):yield 'custom',f'{m}-{d}-{k}-{v}',False
  for k in ['search',*opds_download.CASES]:yield 'opds',f'{k}-{m}-d{d}',True
  for k in ['success','failure','cancel','picker']:yield 'clock',f'{m}-{k}-o0-d{d}',True
  yield 'complete',f'{m}-o0-d{d}-login',True
  for k in ['fetch','login','hub','loopremove']:yield 'plugin',f'{m}-o0-d{d}-{k}',True
  for k in [g['id'] for g in suite['groups'] if g['id'].startswith('fixture-upd-')]+['status-cache','firmware-error','ota','general','font-download','firmware-error-cancel','status-cache-cancel','ota-cancel','font-download-cancel','recovery','firmware-error-repeat','status-cache-repeat']:
   yield 'update',f'{m}-{d}-{k}',network(k)
if __name__=='__main__':
 from collections import Counter
 print(Counter((t,b) for t,n,b in plan()))
