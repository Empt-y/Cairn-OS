#!/usr/bin/env python3
"""Compares the decoder with the reference zstd, which comes with Python 3.14.

    python zstd/tests/against_reference.py [SECONDS] [SEED]

It tries good streams made in many ways, and then damaged ones for as long as you
say. This is the only place that needs the reference, which is written in C: it is
a tool for testing, and no part of it goes into Cairn (see docs/NO_C.md)."""
import os, random, struct, subprocess, sys, time
from collections import Counter
from compression import zstd as z
P = z.CompressionParameter
ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ROOM = 1 << 20

def samples(r):
    "Data of many kinds and sizes."
    words = [bytes(r.choices(b"etaoinshrdlucmfwypvbgkjqxz", k=r.randint(1, 9))) for _ in range(300)]
    text = lambda n: b" ".join(r.choices(words, k=n // 5 + 1))[:n]
    skewed = lambda n, k: bytes(min(255, int(r.expovariate(1 / k))) for _ in range(n))
    for n in (0, 1, 2, 5, 6, 7, 63, 64, 255, 256, 257, 1000, 5000, 65791, 65792, 131071, 131072, 131073, 300000):
        yield f"text {n}", text(n)
        yield f"zeros {n}", bytes(n)
        yield f"noise {n}", r.randbytes(n)
    for k in (.3, 1, 5, 20, 80): yield f"skewed {k}", skewed(150000, k)
    yield "table", b"".join(struct.pack("<IHHd", i, i % 7, r.randint(0, 3), i / 3) for i in range(12000))
    yield "noise then a far copy", (lambda n: n + text(500) + n)(r.randbytes(150000))
    yield "short period", b"".join(bytes(r.choices(b"ab", k=r.randint(1, 12))) * r.randint(1, 40) for _ in range(2000))
    yield "long run", text(3000) + bytes(200000) + text(3000)
    yield "mixed", b"".join(r.choice([text, bytes, r.randbytes, lambda n: skewed(n, 9)])(r.randint(1, 9000)) for _ in range(60))
    here = open(__file__, "rb").read(); yield "this file", here

def streams(r):
    "Those, compressed in many ways."
    for name, data in samples(r):
        for options in ({}, {P.compression_level: -5}, {P.compression_level: 1}, {P.compression_level: 9}, {P.compression_level: 19},
                        {P.checksum_flag: 1}, {P.content_size_flag: 0}, {P.window_log: 10}, {P.window_log: 17, P.enable_long_distance_matching: 1},
                        {P.strategy: z.Strategy.btultra2, P.min_match: 3, P.target_length: 999}):
            yield f"{name} {({k.name: int(v) for k, v in options.items()})}", z.compress(data, options=options)
        # Written in pieces, which makes more blocks and leaves out the size.
        c = z.ZstdCompressor(options={P.checksum_flag: 1, P.compression_level: 3}); out = b""
        for i in range(0, len(data), 7000): out += c.compress(data[i:i + 7000], c.FLUSH_BLOCK)
        yield f"{name} in pieces", out + c.flush()
    a, b = z.compress(b"first " * 50), z.compress(b"second " * 50)
    yield "two frames", a + b
    yield "skippable frames", b"\x50\x2a\x4d\x18\x03\0\0\0abc" + a + b"\x5f\x2a\x4d\x18\0\0\0\0" + b

def expected(stream):
    "The data, or None if the reference refuses it. It has to stay within ROOM, as ours does."
    if not stream: return None # by RFC 8878, though the reference calls it zero frames
    out = b""
    try:
        while stream:
            d = z.ZstdDecompressor(options={z.DecompressionParameter.window_log_max: 31})
            part = d.decompress(stream, max_length=ROOM - len(out) + 1)
            out += part
            if len(out) > ROOM or not d.eof: return None
            stream = d.unused_data
        return out
    except z.ZstdError: return None

def ours(batch):
    data = b"".join(struct.pack("<II", len(s), ROOM) + s for s in batch)
    run = subprocess.run([CHECK], input=data, capture_output=True)
    if run.returncode: sys.exit(f"the decoder crashed:\n{run.stderr.decode()}")
    return run.stdout.decode().split("\n")[:-1]

def xxh64(data):
    "From the reference: the end of a frame with a checksum. It has the low half only."
    return z.compress(data, options={P.checksum_flag: 1})[-4:][::-1].hex()

def damage(r, stream):
    s = bytearray(stream)
    for _ in range(r.choice((1, 1, 1, 2, 4))):
        # Half of the damage goes near the start, where the headers and tables are.
        at = r.randrange(min(len(s), 80) if r.random() < .5 else len(s)) if s else 0
        kind = r.randrange(6)
        if not s: break
        if kind <= 1: s[at] ^= 1 << r.randrange(8)
        elif kind == 2: s[at] = r.choice((0, 1, 127, 128, 255, r.randrange(256)))
        elif kind == 3: del s[at:at + r.randint(1, 4)]
        elif kind == 4: s[at:at] = r.randbytes(r.randint(1, 3))
        else: del s[at:]
    return bytes(s)

def number(data): return int.from_bytes(data, "little")

def reasons_to_differ(stream):
    """What the stream has that the two are known to treat differently. Each time ours
    does what RFC 8878 says, except that it takes larger windows than the reference."""
    found = set()
    try:
        while stream:
            if number(stream[:4]) >> 4 == 0x184D2A5: stream = stream[8 + number(stream[4:8]):]; continue
            flags = stream[4]; at = 5; window = 0
            if not flags & 32: window = (8 + (stream[5] & 7)) << (stream[5] >> 3) + 7; at = 6
            at += (0, 1, 2, 4)[flags & 3]; width = (flags >> 5 & 1, 2, 4, 8)[flags >> 6]
            if flags & 32: window = number(stream[at:at + width]) + 256 * (width == 2)
            at += width; made = 0; last = False
            if window > 1 << 31: found.add("window over 2 GiB")
            while not last and at < len(stream):
                head = number(stream[at:at + 3]); at += 3; last = head & 1; kind = head >> 1 & 3; size = head >> 3
                if kind == 2 and size == 0: found.add("empty block")
                if kind == 2 and size and stream[at] & 3 > 1 and stream[at] & 12: found.add("four streams")
                # Only a block that starts or ends beyond the window can copy from past it.
                if kind == 2 and made + (128 << 10) > window: found.add("past the window")
                made += 128 << 10 if kind == 2 else size
                at += 1 if kind == 1 else size
            stream = stream[at + (flags & 4):]
    except IndexError: pass
    return found

# The answer that ours gives (none, if it decodes the data), what the stream has, and why.
KNOWN = [
    ("BadBitstream", "four streams", "the reference has a fast path that doesn't check where they end"),
    ("BadDistance", "past the window", "the reference allows some copies from past the window"),
    ("", "empty block", "the reference skips a compressed block of 0 bytes, and the checks after it"),
    ("decodes", "window over 2 GiB", "the reference stops there, and ours at 3.75 GiB"),
]

seconds, seed = float(sys.argv[1]) if len(sys.argv) > 1 else 30, int(sys.argv[2]) if len(sys.argv) > 2 else 1
r = random.Random(seed)
subprocess.run(["cargo", "build", "-q", "--release", "-p", "zstd", "--example", "check"], cwd=ROOT, check=True, stderr=subprocess.DEVNULL)
CHECK = os.path.join(os.environ.get("CARGO_TARGET_DIR", f"{ROOT}/target"), "release", "examples", "check" + (".exe" if os.name == "nt" else ""))

good, bad = list(streams(r)), 0
for (name, stream), answer in zip(good, ours([s for _, s in good]), strict=True):
    data = z.decompress(stream)
    if answer.split()[:1] != [str(len(data))] or answer.split()[1][8:] != xxh64(data): bad += 1; print("FAIL ", name, answer)
print(f"{'ok   ' if not bad else 'FAIL '} {len(good)} good streams, {bad} of them wrong")

# Damaged ones: the two should agree on which are still valid, and on what those hold.
start, tried, both, reasons, differ = time.time(), 0, 0, Counter(), Counter()
small = [s for _, s in good if 12 < len(s) < 20000]
while time.time() - start < seconds:
    batch = [damage(r, r.choice(small)) for _ in range(400)]
    for stream, answer in zip(batch, ours(batch), strict=True):
        tried += 1
        want, got = expected(stream), answer.split()
        if len(got) == 1: reasons[got[0]] += 1
        if (want is None) != (len(got) == 1):
            has, short = reasons_to_differ(stream), answer if want is not None else "decodes"
            known = [why for ours_says, what, why in KNOWN if what in has and (short == ours_says or not ours_says and want is not None)]
            kind = f"only ours refuses it: {answer}" if want is not None else "only the reference refuses it"
            kind = f"note  {kind} ({known[0]})" if known else f"FAIL  {kind}"
            if not known: bad += 1
            if not differ[kind]: open(os.path.join(os.path.dirname(CHECK), f"differs{len(differ)}.zst"), "wb").write(stream)
            differ[kind] += 1
        elif want is not None:
            both += 1
            if got[0] != str(len(want)) or got[1][8:] != xxh64(want): bad += 1; print("FAIL  different data from", stream.hex()[:200])
print(f"{tried} damaged streams, of which both decoded {both}")
print("our reasons:", dict(reasons.most_common()))
for kind, n in differ.items(): print(f"{kind}: {n} times")
print(f"{bad} failed" if bad else "all passed")
sys.exit(bad > 0)
