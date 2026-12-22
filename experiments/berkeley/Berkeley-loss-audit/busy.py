import sys,csv,json
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
from itertools import product
from houses import trial
from fallback import decode
from display_site import masks,score
from link_budget import network
exe,root,folder=sys.argv[1:];out=Path(folder);root=Path(root)
n=40
def run(job):
 seed,arm,mode=job
 pace='access'
 opts={'MCRS_RETRY':'echo','MCRS_LENGTHS':'32','MCRS_RF':'-115 6 1 4 3 0 5'}
 if mode.startswith('twice'):
  opts['MCRS_RETRY']='always'
  if mode.endswith('short'):opts['MCRS_LENGTHS']='16'
 elif mode in ('base','noloss','nobg','ideal','nofade','both'):
  if mode in ('noloss','ideal','both'):opts['MCRS_SIM']=f'80 80 1200 1200 0 30 0 {seed+200000} 40 100 500 0 1 0 0 48 0 0'
  if mode in ('nobg','ideal','both'):opts['MCRS_CHANNEL']='3 3 0 1'
  if mode in ('nofade','ideal'):
   opts['MCRS_RF']='-115 6 1 4 0 0 5'
   opts['MCRS_CHANNEL']='3 0 '+('20' if mode=='nofade' else '0')+' 1'
  if mode=='base':opts['MCRS_TRACE']='1'
 elif mode=='random':pace='random'
 else:
  pace='access'
  gap=int(mode[:1])
  opts['MCRS_SIM']=f'80 80 {40*gap} {40*gap} 20 30 0 {seed+200000} 40 100 500 0 1 0 0 48 0 0'
  if mode.endswith('short'):opts['MCRS_LENGTHS']='16'
 raw=trial((exe,n,'berkeley',seed+200000,pace,arm),network(root,n,seed,'high_tx'),opts,capture=True)
 d=decode(raw,n);a,b=masks(d['seen'])
 full,worst,hits,none=score(a,b,set())
 roofed=score(a,b,set(range(n)))
 if mode=='base':
  tx={};rx={};origin={};retry={};miss=[]
  for line in raw.splitlines():
   if line.startswith('MCRS_TX '):
    _,k,j,t,end=line.split();tx[j,end]=k
   if line.startswith('retry '):
    _,k,o=line.split();retry[k]=o
   if line.startswith('origin '):
    _,k,i,t=line.split();origin[k]=int(i)
   if line.startswith('MCRS_RX '):
    _,j,dst,t,p,c=line.split();k=tx[j,t];src=origin[k];dst=int(dst)
    rx.setdefault((src,dst),[]).append((float(p),int(j),c,int(k)))
  for i,got in enumerate(a):
   for j in set(range(n))-{i}-got:
    copies=rx.get((i,j),[])
    miss.append(dict(src=i,dst=j,roof=j in b[i],own=[r for r in copies if r[1]==n+j],strong=max(copies,default=None),copies=copies))
  (out/f'{seed}-{arm}.json').write_text(json.dumps(miss))
 return [seed,arm,mode,full,worst,hits,none,d['ms'],d['retries'],d['errors'],roofed[0]]
seeds=[int(r['seed']) for r in csv.DictReader(open(out/'nice.csv')) if r['n']=='40' and r['pace']=='quiet' and r['arm']=='mcrs_retry']
with ThreadPoolExecutor(6) as pool:
 w=csv.writer(sys.stdout);w.writerow('seed arm mode full worst hits none ms retries errors roof'.split())
 for row in pool.map(run,product(seeds,['off','cpp'],['twice5','twice5short'])):
  w.writerow(row);sys.stdout.flush()
