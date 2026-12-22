"""Conservative directed coverage overlap, based on prior receiver observations."""


def choose(heard, roofs):
    active = set(roofs)
    for r in sorted(roofs, reverse=True):
        others = active - {r}
        if len(heard[r]) < 3:
            continue
        if not any(
            j in heard[r]
            and r in heard[j]
            and len(heard[j] & heard[r]) >= 0.8 * len(heard[r])
            for j in others
        ):
            continue
        if all(sum(k in heard[j] for j in others) >= 2 for k in heard[r]):
            active.remove(r)
    return set(roofs) - active
