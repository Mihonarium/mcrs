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


def roof_plan(ids, samples, minimum=20, threshold=0.8):
    """One BLE roof per site. Each probe row is an intended one-hop reception."""
    ids = set(ids)
    if not 2 <= len(ids) <= 40:
        raise ValueError("expected 2..40 roof IDs")
    links = {(a, b): {} for a in ids for b in ids if a != b}
    for row in samples:
        a, b = int(row["tx"]), int(row["rx"])
        tag = row["probe"].strip()
        if (a, b) not in links or not tag or tag in links[a, b]:
            raise ValueError("invalid or duplicate probe")
        rssi = row["rssi"].strip()
        if rssi and not -160 <= float(rssi) <= 0:
            raise ValueError("invalid RSSI")
        links[a, b][tag] = bool(rssi)
    heard = {a: set() for a in ids}
    for (a, b), obs in links.items():
        if len(obs) < minimum:
            raise ValueError(f"insufficient observations from {a} to {b}")
        if sum(obs.values()) >= len(obs)*threshold:
            heard[a].add(b)
    standby = choose(heard, ids)
    # Never recommend reducing coverage on a disconnected survey.
    for origin in ids:
        reached = {origin}
        todo = [origin]
        while todo:
            new = heard[todo.pop()] - reached
            reached.update(new)
            todo.extend(new - standby)
        if reached != ids:
            return {"connected_via_active": False, "standby": []}
    return {"connected_via_active": True, "standby": sorted(standby)}


if __name__ == "__main__":
    import argparse
    import csv
    import json

    parser = argparse.ArgumentParser(description="Offline advisory for one BLE roof per house")
    parser.add_argument("houses", type=int, help="consecutive roof IDs starting at 0")
    parser.add_argument("probes", type=argparse.FileType("r"))
    args = parser.parse_args()
    print(json.dumps(roof_plan(range(args.houses), csv.DictReader(args.probes))))
