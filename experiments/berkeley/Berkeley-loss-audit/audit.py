import glob,json,collections
stats=collections.Counter()
for file in glob.glob('*.trace'):
 misses=json.load(open(file.replace('.trace','-off.json')))
 tx={};start={};orig={};done=set()
 for line in open(file):
  if line.startswith('origin '):
   k,i,t=map(int,line.split()[1:]);start.setdefault(i,t);orig[k]=i
  elif line.startswith('MCRS_TX '):
   k,j,t,e=map(int,line.split()[1:]);tx[j,e]=orig[k]
  elif line.startswith('MCRS_RX '):
   _,j,d,t,p,code=line.split();j,d,t=map(int,[j,d,t]);src=tx[j,t]
   if code in ('clean','captured') and t-start[src]<=30000:done.add((src,d))
 for m in misses:
  if (m['src'],m['dst']) in done:stats['decoded_then_dropped']+=1
  elif m['roof']:stats['roof_only']+=1
  else:stats['neither']+=1
print(stats)
