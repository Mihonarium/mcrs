import csv,glob,collections,json,statistics
a=collections.defaultdict(list)
for r in list(csv.DictReader(open('results.csv')))+list(csv.DictReader(open('twice.csv')))+list(csv.DictReader(open('busy.csv'))):
 a[r['arm'],r['mode']].append([100*int(r['full'])/40,100*int(r['worst'])/39,100*int(r['hits'])/1560,int(r['ms'])/40000,int(r['full'])==40,int(r['none']),100*int(r['roof'])/40,int(r['errors'])])
for k,v in sorted(a.items()):
 print(*k,len(v),*[round(statistics.mean(x),3) for x in zip(*v)])
for arm in ['off','cpp']:
 data=[(f,r) for f in glob.glob('*-'+arm+'.json') for r in json.load(open(f))]
 print(arm,len(data),len(set((f,r['src']) for f,r in data)))
 for roof in (True,False):
  hits=[r for f,r in data if r['roof']==roof]
  print(roof,len(hits),collections.Counter(tuple(c[2] for c in r['own']) for r in hits),collections.Counter(r['strong'][2] if r['strong'] else 'nothing' for r in hits))
 print(collections.Counter(len([x for g,x in data if g==f and x['src']==s]) for f,s in set((g,r['src']) for g,r in data)))
