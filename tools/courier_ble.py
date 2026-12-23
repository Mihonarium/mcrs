"""Dedicated MeshCore mailbox bridge. Only 'serve --live' opens BLE."""
import argparse
import asyncio
import base64
import hashlib
import json
import os
from pathlib import Path
import time

from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from courier import ALL, Mail

PUBLIC = bytes.fromhex("8b3387e9c5cdea6ac9e5edbaa115cd72")
TYPE = 0xFFFF
PREFIX = "!M1"


def route(keys, contacts, turn):
    for i in range(len(keys)):
        key = keys[(i+turn) % len(keys)]
        if key in contacts and contacts[key]["type"] == 1 and sum(k.startswith(key[:12]) for k in contacts) == 1:
            return key
    return None


def incoming(mail, event, channel):
    from meshcore import EventType as E
    p = event.payload
    if event.type == E.CHANNEL_DATA_RECV and p["channel_idx"] == channel and p["data_type"] == TYPE:
        return mail.receive(bytes.fromhex(p["payload"]), True)
    if event.type == E.CONTACT_MSG_RECV and p["txt_type"] == 0 and p["text"].startswith(PREFIX):
        try:
            frame = base64.b64decode(p["text"][len(PREFIX):], validate=True)
        except ValueError:
            return False
        return mail.receive(frame, False)
    return False


async def transmit(device, mail, config, job):
    from meshcore import EventType as E
    number, peer, frame, attempts = job
    if peer == ALL:
        event = await device.commands.send_channel_data(config["channel"], TYPE, frame)
        ok = event.type == E.OK
    else:
        contacts = await device.commands.get_contacts()
        if contacts.type != E.CONTACTS:
            raise ConnectionError("contacts")
        row = mail.q("select tries from pending where id=? and peer=?", (frame[:16],peer)).fetchone()
        turn = attempts + (max(0,row[0]-1) if row else 0)
        key = route(config["members"][peer]["radios"], contacts.payload, turn)
        ok = False
        if key:
            event = await device.commands.send_msg(key, PREFIX+base64.b64encode(frame).decode())
            ok = event.type == E.MSG_SENT
    mail.finish(number, ok)
    print(int(time.time()), "queued" if ok else "deferred", peer, frame[:16].hex(), frame[16], flush=True)
    return ok


async def serve(mail, config):
    from meshcore import MeshCore, EventType as E
    channel = config["channel"]
    ready = 0
    while True:
        for endpoint in config["local"]:
            device = None
            try:
                device = await asyncio.wait_for(MeshCore.create_ble(address=endpoint["address"], auto_reconnect=False), 40)
                if device.self_info["public_key"] != endpoint["radio"]:
                    raise PermissionError("local radio mismatch")
                info = await asyncio.wait_for(device.commands.get_channel(channel), 15)
                if (info.type != E.CHANNEL_INFO or info.payload["channel_idx"] != channel or
                        info.payload["channel_secret"] in (PUBLIC, bytes(16)) or
                        hashlib.sha256(info.payload["channel_secret"]).hexdigest() != config["channel_hash"]):
                    raise PermissionError("channel mismatch")
                while True:
                    for _ in range(8):
                        event = await asyncio.wait_for(device.commands.get_msg(), 15)
                        if event.type == E.NO_MORE_MSGS:
                            break
                        if event.type == E.ERROR:
                            raise ConnectionError("get_msg")
                        verified = incoming(mail, event, channel)
                        print(int(time.time()), "rx", event.type.name, event.payload.get("SNR"), verified, flush=True)
                    if time.monotonic() >= ready:
                        job = mail.next_job()
                        if job:
                            ready = time.monotonic()+10
                            if not await asyncio.wait_for(transmit(device,mail,config,job), 30):
                                break
                    await asyncio.sleep(1)
            except (BufferError, PermissionError):
                raise
            except Exception as exc:
                print("reconnecting", type(exc).__name__, flush=True)
            finally:
                if device:
                    try:
                        await asyncio.wait_for(device.disconnect(), 10)
                    except Exception:
                        pass
            await asyncio.sleep(5)


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path)
    sub = parser.add_subparsers(dest="action", required=True)
    sub.add_parser("keygen")
    sub.add_parser("send").add_argument("text")
    sub.add_parser("pull").add_argument("peer", type=int)
    sub.add_parser("show")
    sub.add_parser("serve").add_argument("--live", required=True, action="store_true")
    args = parser.parse_args()
    root = args.directory.expanduser()
    private = root/"signing.key"
    if args.action == "keygen":
        root.mkdir(mode=0o700, exist_ok=True)
        key = Ed25519PrivateKey.generate()
        with private.open("xb") as f:
            f.write(key.private_bytes_raw())
        print(key.public_key().public_bytes_raw().hex())
        return
    key = Ed25519PrivateKey.from_private_bytes(private.read_bytes())
    cfg = json.loads((root/"group.json").read_text())
    members = cfg["members"]
    radios = [k for m in members for k in m["radios"]]
    if (not 0 <= cfg["channel"] < 40 or not cfg["local"] or any(not m["radios"] for m in members) or
            any(len(bytes.fromhex(k)) != 32 or k != bytes.fromhex(k).hex() for k in radios) or
            len(set(radios)) != len(radios)):
        parser.error("need distinct canonical full radio keys")
    mail = Mail(root/"mail.db", key, [bytes.fromhex(m["sign"]) for m in members], bytes.fromhex(cfg["channel_hash"]))
    if any(not p["address"] or p["radio"] not in members[mail.me]["radios"] for p in cfg["local"]):
        parser.error("unregistered local radio")
    if args.action == "send":
        print(mail.send(args.text).hex())
    elif args.action == "pull":
        mail.pull(args.peer)
    elif args.action == "show":
        for mid, author, seq, claimed, seen, text in mail.q("select id,author,seq,claimed,seen,text from mail order by rowid"):
            print(json.dumps(dict(id=mid.hex(),author=author,seq=seq,claimed=claimed,local=seen,text=text,
                pending=[r[0] for r in mail.q("select peer from pending where id=?", (mid,))],
                receipts=mail.q("select peer,claimed,seen from receipts where id=?", (mid,)).fetchall())))
    else:
        asyncio.run(serve(mail,cfg))


if __name__ == "__main__":
    main()
