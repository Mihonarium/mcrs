"""Optional numbered, independently readable group text. Caller supplies unique ID."""

import re
from roof import seal, unseal


def parts(name, text, mid):
    if not re.fullmatch("[0-9a-f]{8}", mid) or not text.strip() or "\0" in text:
        raise ValueError("invalid message")
    limit = 57 - len(name.encode()) - len("[12345678 1/9] ")
    chunks = [""]
    for c in text:
        if len(c.encode()) > limit:
            raise ValueError("name too long")
        if len((chunks[-1] + c).encode()) > limit:
            chunks.append("")
        chunks[-1] += c
    if len(chunks) > 9:
        raise ValueError("more than nine parts")
    return [f"[{mid} {i+1}/{len(chunks)}] {v}" for i, v in enumerate(chunks)]


def join(key, frames):
    chunks = {}
    header = None
    for data in frames:
        v = unseal(key, data)
        if not v:
            raise ValueError("invalid frame")
        m = re.fullmatch(r"([^:]+): \[([0-9a-f]{8}) ([1-9])/([1-9])\] (.+)", v[1], re.S)
        if not m:
            raise ValueError("invalid header")
        name, mid, i, n, body = m.groups()
        if (
            header
            and header != (name, mid, n)
            or i > n
            or chunks.setdefault(i, body) != body
        ):
            raise ValueError("mixed or conflicting parts")
        header = name, mid, n
    return (
        "".join(chunks[k] for k in sorted(chunks))
        if header and len(chunks) == int(header[2])
        else None
    )
