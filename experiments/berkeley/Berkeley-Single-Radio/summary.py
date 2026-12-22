import sys,csv,collections,statistics
for file in sys.argv[1:]:
 d=collections.defaultdict(list)
 for r in csv.DictReader(open(file)):
    n=int(r['n'])
    d[r['case'],r['arm']].append([100*int(r['full'])/n,100*int(r['worst'])/(n-1),*[int(r[k]) for k in 'missed ms none partial roofmiss eligible'.split()],100*int(r['weak'])/(n-1)])
 for k,rows in sorted(d.items()):
    print(*k,len(rows),*[round(statistics.mean(a) if j in (0,1,7,8) else sum(a)/(1000 if j==3 else 1),2) for j,a in enumerate(zip(*rows))])
