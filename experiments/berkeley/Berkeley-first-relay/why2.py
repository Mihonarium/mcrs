from fallback import decode
from display_site import masks
import collections as c, glob

counts = c.Counter()
reasons = c.defaultdict(c.Counter)
for file in glob.glob("78*-*"):
    s, arm = file.split("-")
    raw = open(file).read()
    a, b = masks(decode(raw, 40)["seen"])
    src = {}
    tx = c.defaultdict(list)
    rx = c.defaultdict(list)
    tr = {}
    retry = set()
    t0 = {}
    for l in raw.splitlines():
        if l.startswith("origin"):
            _, k, j, t = l.split()
            src[k] = int(j)
            t0.setdefault(int(j), int(t))
        if l.startswith("retry "):
            retry.add(src[l.split()[2]])
        if l.startswith("MCRS_TX "):
            _, k, j, t, e = l.split()
            j, t, e = map(int, (j, t, e))
            tx[src[k]].append((j, t, e))
            tr[j, e] = src[k]
        if l.startswith("MCRS_RX "):
            _, j, h, t, p, code = l.split()
            j, h, t = map(int, (j, h, t))
            if j >= 40 and h >= 40:
                rx[tr[j, t]].append((h, float(p), code))
    for j in range(40):
        r = [h for h, t, e in tx[j] if h >= 40 and e <= t0[j] + 30000]
        if len(a[j]) == 0:
            counts[arm, len(r), j in retry] += 1
            if len(r) == 1:
                reasons[arm].update(code for h, p, code in rx[j])
                if j == 2 and s == "780117":
                    print(
                        tx[j],
                        c.Counter(code for h, p, code in rx[j]),
                        sorted(rx[j], key=lambda x: -x[1])[:4],
                    )
                if j == 2 and s == "780117":
                    for k, evs in tx.items():
                        for h, t, e in evs:
                            if e > tx[j][-1][1] - 30 and t < tx[j][-1][2]:
                                print(k, h, t, e)
print(counts, reasons)
