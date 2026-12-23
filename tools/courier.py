"""Optional signed group mail over stock MeshCore transports. One serving process per DB."""
import hashlib
import sqlite3
import struct
import time
from contextlib import contextmanager

from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey

HEADER = struct.Struct(">BBBII")
POST, ACK, PULL, ALL = 1, 2, 3, 255
LIMIT = 10000


def digest(data):
    return hashlib.sha256(data).digest()[:16]


def parts(blob, group):
    step = 144 if group else 96
    count = (len(blob) + step - 1) // step
    for i in range(count):
        yield digest(blob) + bytes([i, count]) + blob[i*step:(i+1)*step]


class Mail:
    def __init__(self, path, key, roster, channel_hash, clock=time.time):
        if not 2 <= len(roster) <= 40 or len(set(roster)) != len(roster) or len(channel_hash) != 32:
            raise ValueError("invalid group")
        self.keys = list(map(Ed25519PublicKey.from_public_bytes, roster))
        self.me = roster.index(key.public_key().public_bytes_raw())
        self.key, self.clock = key, clock
        self.domain = b"MCRS courier v1\0" + channel_hash + b"".join(roster)
        self.db = sqlite3.connect(path, timeout=10, isolation_level=None)
        self.q = self.db.execute
        self.q("pragma journal_mode=wal")
        self.q("pragma synchronous=full")
        self.db.executescript("""
        create table if not exists identity(id integer primary key, binding blob, seq integer);
        create table if not exists mail(id blob primary key, author, seq, claimed, seen, text, signed, unique(author,seq));
        create table if not exists receipts(id, peer, claimed, seen, signed, primary key(id,peer));
        create table if not exists pending(id, peer, tries, due, primary key(id,peer));
        create table if not exists pulls(peer primary key, seq, seen);
        create table if not exists pieces(id, width, pos, count, part, seen, primary key(id,width,pos));
        create table if not exists jobs(job integer primary key autoincrement, id, peer, pos, frame, due, attempts default 0, unique(id,peer,pos));
        create table if not exists offered(id, peer, pos, first, last, offers, primary key(id,peer,pos));
        create table if not exists acktime(id primary key, stamp);
        """)
        with self.tx():
            binding = self.domain + bytes([self.me])
            self.q("insert or ignore into identity values(1,?,0)", (binding,))
            if self.q("select binding from identity").fetchone()[0] != binding:
                raise ValueError("wrong database for identity/group")

    @contextmanager
    def tx(self):
        self.q("begin immediate")
        try:
            yield
            self.db.commit()
        except BaseException:
            self.db.rollback()
            raise

    def sign(self, kind, peer, body, now):
        self.q("update identity set seq=seq+1")
        seq = self.q("select seq from identity").fetchone()[0]
        raw = HEADER.pack(kind, self.me, peer, seq, now) + body
        return raw + self.key.sign(self.domain + raw)

    def enqueue(self, blob, peer, due):
        if self.q("select count(*) from jobs").fetchone()[0] >= 512:
            raise BufferError("outbox full")
        for i, frame in enumerate(parts(blob, peer == ALL)):
            self.q("insert or ignore into jobs(id,peer,pos,frame,due) values(?,?,?,?,?)",
                   (digest(blob), peer, i, frame, due))

    def send(self, text):
        with self.tx():
            now = int(self.clock())
            blob = self.sign(POST, ALL, text.encode(), now)
            mid = digest(blob)
            if not self.accept(blob, now, True):
                raise ValueError("expected 1..512 UTF-8 bytes")
            self.enqueue(blob, ALL, now)
            for peer in range(len(self.keys)):
                if peer != self.me:
                    self.q("insert into pending values(?,?,0,?)", (mid, peer, now+180+peer*10))
            return mid

    def pull(self, peer):
        if peer == self.me or peer not in range(len(self.keys)):
            raise ValueError("invalid peer")
        with self.tx():
            now = int(self.clock())
            self.enqueue(self.sign(PULL, peer, b"", now), peer, now)

    def repair(self, now, peer=None):
        # One oldest due message. Two automatic rounds, later repairs on explicit polls.
        where, args = ("tries<2", ()) if peer is None else ("peer=?", (peer,))
        row = self.q("select id,peer,tries,signed from pending join mail using(id) where "
                     + where + " and due<=? order by due,seq limit 1", (*args, now)).fetchone()
        if row:
            mid, dst, tries, blob = row
            self.enqueue(blob, dst, now)
            self.q("update pending set tries=tries+1,due=? where id=? and peer=?",
                   (now+(600 if tries == 0 else 1200), mid, dst))

    def receive(self, frame, group):
        width = 144 if group else 96
        if not 18 < len(frame) <= width+18:
            return False
        mid, pos, count, part = frame[:16], frame[16], frame[17], frame[18:]
        if not pos < count <= (587+width-1)//width or (pos+1 < count and len(part) != width):
            return False
        with self.tx():
            now = int(self.clock())
            self.q("delete from pieces where seen<?", (now-3600,))
            if self.q("select count(*) from pieces").fetchone()[0] >= 512:
                return False
            self.q("insert or replace into pieces values(?,?,?,?,?,?)", (mid,width,pos,count,part,now))
            rows = self.q("select part from pieces where id=? and width=? and count=? order by pos",
                          (mid,width,count)).fetchall()
            if len(rows) != count:
                return False
            self.q("delete from pieces where id=? and width=?", (mid,width))
            blob = b"".join(r[0] for r in rows)
            return digest(blob) == mid and self.accept(blob, now)

    def accept(self, blob, now, local=False):
        if not 75 <= len(blob) <= 587:
            return False
        kind, src, dst, seq, stamp = HEADER.unpack_from(blob)
        if src >= len(self.keys) or (src == self.me) != local or dst != (ALL if kind == POST else self.me):
            return False
        try:
            self.keys[src].verify(blob[-64:], self.domain + blob[:-64])
        except InvalidSignature:
            return False
        body = blob[11:-64]
        if kind == POST and body:
            try:
                text = body.decode()
            except UnicodeError:
                return False
            mid = digest(blob)
            old = self.q("select id from mail where author=? and seq=?", (src,seq)).fetchone()
            if old and old[0] != mid:
                return False
            if not old:
                if self.q("select count(*) from mail").fetchone()[0] >= LIMIT:
                    raise BufferError("mail archive full")
                self.q("insert into mail values(?,?,?,?,?,?,?)", (mid,src,seq,stamp,now,text,blob))
            if not local and not self.q("select 1 from acktime where id=? and stamp>?", (mid,now-60)).fetchone():
                self.enqueue(self.sign(ACK, src, mid, now), src, now+3*self.me)
                self.q("insert or replace into acktime values(?,?)", (mid,now))
            return True
        if kind == ACK and len(body) == 16:
            if self.q("delete from pending where id=? and peer=?", (body,src)).rowcount:
                self.q("insert into receipts values(?,?,?,?,?)", (body,src,stamp,now,blob))
                self.q("delete from jobs where id=? and peer=?", (body,src))
                return True
        if kind == PULL and not body:
            if not self.q("select 1 from pulls where peer=? and (seq>=? or seen>?)", (src,seq,now-60)).fetchone():
                self.q("insert or replace into pulls values(?,?,?)", (src,seq,now))
                self.q("""update pending set due=? where peer=? and id=(
                    select id from pending where peer=? order by tries,due,rowid limit 1)""", (now,src,src))
                self.repair(now, src)
                return True
        return False

    def next_job(self):
        now = int(self.clock())
        with self.tx():
            if not self.q("select 1 from jobs where due<=?", (now,)).fetchone():
                self.repair(now)
            return self.q("select job,peer,frame,attempts from jobs where due<=? order by due,job limit 1", (now,)).fetchone()

    def finish(self, job, success):
        now = int(self.clock())
        with self.tx():
            if success:
                self.q("""insert into offered select id,peer,pos,?,?,1 from jobs where job=?
                          on conflict(id,peer,pos) do update set last=excluded.last,offers=offers+1""", (now,now,job))
                self.q("delete from jobs where job=?", (job,))
                # Keep first-offer evidence for posts, bound transient control history.
                self.q("""delete from offered where rowid in
                          (select rowid from offered where last<? and id not in (select id from mail) limit 32)""",
                       (now-86400,))
            else:
                self.q("update jobs set attempts=attempts+1,due=? where job=?", (now+60,job))
