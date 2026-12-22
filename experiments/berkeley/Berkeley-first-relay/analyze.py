from fallback import decode
from display_site import masks
import collections as c, glob, json

rows = {}
for file in glob.glob("78*-*"):
    s, arm = file.split("-")
    raw = open(file).read()
    d = decode(raw, 40)
    a, b = masks(d["seen"])
    src = {}
    tx = c.defaultdict(list)
    rx = c.defaultdict(list)
    t0 = {}
    retry = set()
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
            if j < 40:
                src[j, e] = j
        if l.startswith("MCRS_RX "):
            _, j, h, t, p, code = l.split()
            j, h, t = map(int, (j, h, t))
            if j < 40 and h == j + 40:
                rx[j].append(code)
    for j in range(40):
        r = [h for h, t, e in tx[j] if h >= 40 and e <= t0[j] + 30000]
        cl = [h for h, t, e in tx[j] if h < 40 and e <= t0[j] + 30000]
        miss = 39 - len(a[j])
        rows[int(s), j, arm] = (
            miss,
            len(set(r)),
            len(cl),
            rx[j],
            len(b[j]),
            j in retry,
            39 - len(a[j] | b[j]),
        )
for arm in ["off", "cpp"]:
    rr = [r for (s, j, k), r in rows.items() if k == arm]
    print(
        arm,
        "misses",
        sum(r[0] for r in rr),
        "excluding roof heard",
        sum(r[-1] for r in rr),
    )
    for low, high in [(0, 0), (1, 4), (5, 19), (20, 34), (35, 40)]:
        sub = [r for r in rr if low <= r[1] <= high]
        print(
            low,
            high,
            len(sub),
            sum(r[0] for r in sub),
            sum(r[0] == 39 for r in sub),
            sum(r[0] > 0 for r in sub),
        )
    for low, high in [(39, 39), (30, 38), (2, 29), (1, 1)]:
        sub = [r for r in rr if low <= r[0] <= high]
        print(
            "miss",
            low,
            len(sub),
            sum(r[0] for r in sub),
            c.Counter(r[2] for r in sub),
            c.Counter(x for r in sub for x in r[3]),
            c.Counter(r[4] for r in sub).most_common(4),
        )
    print("no relay", c.Counter(tuple(r[3]) for r in rr if r[1] == 0))
deltas = [
    (r[0] - rows[s, j, "cpp"][0], s, j, r, rows[s, j, "cpp"])
    for (s, j, k), r in rows.items()
    if k == "off"
]
print(
    "wins loss tie",
    c.Counter((x > 0) - (x < 0) for x, *_ in deltas),
    sum(x for x, *_ in deltas if x > 0),
    sum(x for x, *_ in deltas if x < 0),
)
for x in sorted(deltas, reverse=True)[:8]:
    print(x)
