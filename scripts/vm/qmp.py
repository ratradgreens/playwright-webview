#!/usr/bin/env python3
"""Drives a headless test VM through QEMU's QMP socket: screenshots, clicks, typing. Nothing appears on
the host desktop. start-vm.sh opens the socket at VM_DIR/<name>/qmp.sock.

  qmp.py SOCK shot OUT.png            screenshot of the guest display
  qmp.py SOCK click X Y [right]       click at guest pixel X,Y (needs the default tablet mouse)
  qmp.py SOCK move X Y
  qmp.py SOCK type TEXT               types ASCII text
  qmp.py SOCK key KEY[+KEY...]        presses a combo, QEMU key names: ret, tab, esc, meta_l+q, ...
  qmp.py SOCK size                    guest display size
  qmp.py SOCK hmp 'info status'       any human monitor command
"""
import json, os, socket, struct, sys, tempfile, time, zlib

def connect(path):
    s = socket.socket(socket.AF_UNIX)
    s.connect(path)
    f = s.makefile("rwb")
    json.loads(f.readline())  # greeting
    cmd(f, "qmp_capabilities")
    return f

def cmd(f, name, **args):
    f.write(json.dumps({"execute": name, "arguments": args}).encode() + b"\n")
    f.flush()
    while True:
        r = json.loads(f.readline())
        if "event" in r:
            continue
        if "error" in r:
            raise SystemExit(f"{name}: {r['error'].get('desc')}")
        return r.get("return")

def read_ppm(path):
    data = open(path, "rb").read()
    parts, pos = [], 0
    while len(parts) < 4:
        while data[pos:pos + 1].isspace():
            pos += 1
        end = pos
        while not data[end:end + 1].isspace():
            end += 1
        parts.append(data[pos:end])
        pos = end
    w, h = int(parts[1]), int(parts[2])
    return w, h, data[pos + 1:pos + 1 + w * h * 3]

def write_png(path, w, h, rgb):
    raw = b"".join(b"\0" + rgb[y * w * 3:(y + 1) * w * 3] for y in range(h))
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw, 6)) + chunk(b"IEND", b"")
    open(path, "wb").write(png)

def size(f):
    with tempfile.TemporaryDirectory() as d:
        p = os.path.join(d, "s.ppm")
        cmd(f, "screendump", filename=p)
        w, h, _ = read_ppm(p)
    return w, h

def shot(f, out):
    with tempfile.TemporaryDirectory() as d:
        p = os.path.join(d, "s.ppm")
        cmd(f, "screendump", filename=p)
        w, h, rgb = read_ppm(p)
    write_png(out, w, h, rgb)
    return w, h

def move(f, x, y):
    w, h = size(f)
    ev = lambda axis, v, m: {"type": "abs", "data": {"axis": axis, "value": int(v * 0x7FFF / max(m - 1, 1))}}
    cmd(f, "input-send-event", events=[ev("x", x, w), ev("y", y, h)])

def click(f, x, y, button="left"):
    move(f, x, y)
    time.sleep(0.05)
    for down in (True, False):
        cmd(f, "input-send-event", events=[{"type": "btn", "data": {"down": down, "button": button}}])
        time.sleep(0.08)

SHIFTED = {'!': '1', '@': '2', '#': '3', '$': '4', '%': '5', '^': '6', '&': '7', '*': '8', '(': '9', ')': '0',
           '_': 'minus', '+': 'equal', '{': 'bracket_left', '}': 'bracket_right', '|': 'backslash', ':': 'semicolon',
           '"': 'apostrophe', '<': 'comma', '>': 'dot', '?': 'slash', '~': 'grave_accent'}
PLAIN = {' ': 'spc', '-': 'minus', '=': 'equal', '[': 'bracket_left', ']': 'bracket_right', '\\': 'backslash',
         ';': 'semicolon', "'": 'apostrophe', ',': 'comma', '.': 'dot', '/': 'slash', '`': 'grave_accent', '\n': 'ret', '\t': 'tab'}

def keys(f, names):
    qk = lambda n: {"type": "qcode", "data": n}
    cmd(f, "send-key", keys=[qk(n) for n in names])
    time.sleep(0.04)

def type_text(f, text):
    for c in text:
        if c.isalpha() and c.isascii():
            keys(f, ["shift", c.lower()] if c.isupper() else [c])
        elif c.isdigit():
            keys(f, [c])
        elif c in PLAIN:
            keys(f, [PLAIN[c]])
        elif c in SHIFTED:
            keys(f, ["shift", SHIFTED[c]])
        else:
            raise SystemExit(f"cannot type {c!r}")

def main():
    if len(sys.argv) < 3:
        raise SystemExit(__doc__)
    f = connect(sys.argv[1])
    op, a = sys.argv[2], sys.argv[3:]
    if op == "shot":
        print("%dx%d" % shot(f, a[0]))
    elif op == "size":
        print("%dx%d" % size(f))
    elif op == "click":
        click(f, int(a[0]), int(a[1]), a[2] if len(a) > 2 else "left")
    elif op == "move":
        move(f, int(a[0]), int(a[1]))
    elif op == "type":
        type_text(f, " ".join(a))
    elif op == "key":
        keys(f, a[0].split("+"))
    elif op == "hmp":
        print(cmd(f, "human-monitor-command", **{"command-line": " ".join(a)}))
    else:
        raise SystemExit(__doc__)

if __name__ == "__main__":
    main()
