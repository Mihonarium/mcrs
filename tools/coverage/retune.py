"""Single synthesized receive stream. B uses time-shifted bursts at same sites."""

from collections import defaultdict
from bisect import bisect_right


def schedule(path, output, end, dwell, shift, gap=50):
    data = defaultdict(list)
    for line in path.read_text().splitlines():
        t, i, p, c = line.split()
        data[i].append((int(t), float(p), int(c)))
    with output.open("w") as f:
        for i, rows in data.items():
            times = [r[0] for r in rows]
            events = set(times) | {(t - shift) % end for t in times} | {0, end - shift}
            if dwell:
                for t in range(dwell, end, dwell):
                    events.update([t, t + gap])
            last = None
            for t in sorted(events):
                if t >= end:
                    continue
                b = not dwell or (t // dwell) % 2
                idx = bisect_right(times, (t + shift) % end if b else t) - 1
                state = rows[idx][1:] if idx >= 0 else (0.0, 0)
                if state != last:
                    print(t, i, *state, file=f)
                    last = state
