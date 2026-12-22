#!/usr/bin/env python3
"""Makes streams.txt: small streams that between them use every part of the format.

Each line has a name, the length of the original, the low half of its XXH64 hash
and the stream. The reference zstd in Python 3.14 made most of them, and has
checked them all. Also makes bad.txt, where a line has a name, the error that the
stream should give and the stream. The tests and the Rattle twin only read the
files, so this never has to run again."""
import os, random, struct
from compression import zstd as z
P = z.CompressionParameter
r = random.Random(2026)
words = [bytes(r.choices(b"etaoinshrdlucmfw", k=r.randint(2, 8))) for _ in range(60)]
def text(n): return b" ".join(r.choices(words, k=n))
def skewed(n, k): return bytes(min(255, int(r.expovariate(1 / k))) for _ in range(n))
lines = []
def add(name, data, stream):
    assert z.decompress(stream) == data
    half = z.compress(data, options={P.checksum_flag: 1})[-4:][::-1].hex()
    lines.append(f"{name};{len(data)};{half};{stream.hex()}")
def pack(name, data, **options): add(name, data, z.compress(data, options={getattr(P, k): v for k, v in options.items()}))
def pieces(name, parts, **options):
    c = z.ZstdCompressor(options={getattr(P, k): v for k, v in options.items()})
    add(name, b"".join(parts), b"".join(c.compress(p, c.FLUSH_BLOCK) for p in parts) + c.flush())

pack("empty", b"", checksum_flag=1)
pack("one byte", b"x")
pack("too random to shrink", r.randbytes(90), checksum_flag=1)
pack("one byte repeated", b"a" * 300000, checksum_flag=1)
pack("a sentence", b"the cat sat on the mat, and then the cat sat on the hat")
pack("short text", text(60), checksum_flag=1)
pack("text", text(900), checksum_flag=1, compression_level=19)
pack("text, no size given", text(300), content_size_flag=0)
pack("literals only, four streams", skewed(1500, 6), checksum_flag=1)
pack("literals only, one stream", skewed(230, 3))
pack("many different bytes", skewed(900, 30), checksum_flag=1)
pack("a table of numbers", b"".join(struct.pack("<IHH", i, i % 7, r.randint(0, 3)) for i in range(250)), checksum_flag=1)
pack("one short pattern", b"abcde" * 4000 + b"!", checksum_flag=1)
pack("rows that nearly repeat", b"".join(b"row %d of the table\n" % (i % 13) for i in range(200)), compression_level=12)
pack("a small window", text(500), window_log=10, compression_level=3)
mixed = [text(150), text(150), text(150), b"z" * 500, r.randbytes(60), text(100)]
pieces("many blocks", mixed, checksum_flag=1)
pieces("blocks that share tables", [skewed(400, 5) for _ in range(3)] + [text(80) for _ in range(3)], checksum_flag=1, compression_level=9)
pieces("same distances again", [b"".join(b"%04d,on ,%s;" % (i * 37 % 997, r.choice((b"a", b"b"))) for i in range(120)) for _ in range(3)], compression_level=16)
a, b = b"first " * 20, b"second " * 20
add("two frames, and one to skip", a + b, z.compress(a) + b"\x53\x2a\x4d\x18\x05\0\0\0ab\0cd" + z.compress(b, options={P.checksum_flag: 1}))

# The reference rarely picks some ways to store a table, so search for streams that have them.
def modes(stream):
    "How each table in a frame of ours is stored: 1 is one symbol, and 3 is the last block's."
    flags = stream[4]; at = 5 + (not flags & 32) + [flags >> 5 & 1, 2, 4, 8][flags >> 6]; found = set()
    while True:
        head = int.from_bytes(stream[at:at + 3], "little"); at += 3; size = head >> 3
        if head >> 1 & 3 == 2:
            block = stream[at:]; kind, form = block[0] & 3, block[0] >> 2 & 3
            n = (1, 2, 1, 3)[form] if kind < 2 else (3, 3, 4, 5)[form]; first = int.from_bytes(block[:n], "little")
            width = (10, 10, 14, 18)[form]; count = first >> (3 if n == 1 else 4)
            n += count if kind == 0 else 1 if kind == 1 else first >> (4 + width) & (1 << width) - 1
            found.add(("literals", kind)); sequences = block[n]; n += 1 + (sequences > 127) + (sequences > 254)
            if sequences: found |= {(name, block[n] >> shift & 3) for name, shift in (("counts", 6), ("offsets", 4), ("lengths", 2))}
        at += 1 if head >> 1 & 3 == 1 else size
        if head & 1: return found
def x_between(r): base = r.randbytes(300); return [base, b"".join(b"x" + base[i * 77 % 280:][:20] for i in range(12))]
def rows(r): return [b"".join(struct.pack("<IHH", i, r.randint(0, 6), r.randint(0, 3)) for i in range(60)) for _ in range(3)]
for wanted, make, level in ((("literals", 1), x_between, 19), (("counts", 1), x_between, 1), (("offsets", 1), rows, 19),
                            (("offsets", 3), rows, 9), (("lengths", 3), rows, 19)):
    for seed in range(5000):
        parts = make(random.Random(seed)); c = z.ZstdCompressor(options={P.compression_level: level, P.checksum_flag: 1})
        stream = b"".join(c.compress(part, c.FLUSH_BLOCK) for part in parts) + c.flush()
        if wanted in modes(stream): add("a table of %s in mode %d" % wanted, b"".join(parts), stream); break
    else: raise SystemExit(f"nothing has {wanted}")

# The rest is made by hand, because the reference never writes these.
MAGIC = b"\x28\xb5\x2f\xfd"
def frame(*blocks, window=0x50, flags=0, extra=b""):
    "A frame with a window of 1 MiB, or whatever the window byte says."
    head = MAGIC + bytes([flags]) + (b"" if flags & 32 else bytes([window])) + extra
    return head + b"".join((size << 3 | kind << 1 | (i == len(blocks) - 1)).to_bytes(3, "little") + data for i, (kind, size, data) in enumerate(blocks))
def raw(data): return 0, len(data), data
def repeat(byte, n): return 1, n, byte
def packed(*parts): return 2, len(b"".join(parts)), b"".join(parts)
def plain(data): return bytes([len(data) << 3]) + data                              # literals, as they are
def repeated(byte, n): return (n << 4 | 0b1101).to_bytes(3, "little") + byte        # literals, all the same
def bits(*fields):
    "A stream of (value, width) fields, to be read backwards."
    text = "1" + "".join(format(value, f"0{width}b") if width else "" for value, width in fields)
    return int(text, 2).to_bytes((len(text) + 7) // 8, "little")
NONE = b"\0"
def sequence(literals, offset, length, *fields, count=b"\1"):
    "Sequences that all have these three codes, followed by their extra bits."
    return count + bytes([0x54, literals, offset, length]) + bits(*fields)
def huffman(tree, streams, count, kind=2, form=0):
    width, size = ((10, 3), (10, 3), (14, 4), (18, 5))[form]; body = tree + streams
    return (kind | form << 2 | count << 4 | len(body) << (4 + width)).to_bytes(size, "little") + body
def four(*streams): return struct.pack("<3H", *map(len, streams[:3])) + b"".join(streams)
def by_hand(name, stream): add(name, z.decompress(stream), stream)
TWO = b"\x80\x10"                                        # a tree where bytes 0 and 1 have one bit each
DEEP = b"\x8a\x11\x23\x45\x67\x89\xa0"                    # one where byte 11 has 1 bit, and 0 and 1 have 11
A = raw(b"abcdefghijklm")

by_hand("a dictionary number of zero", frame(A, flags=3, extra=bytes(4)))
by_hand("a size of eight bytes", frame(A, flags=0xC0, extra=struct.pack("<Q", 13)))
by_hand("a window between powers of two", frame(repeat(b"w", 1920), window=7))
by_hand("codes of eleven bits", frame(packed(huffman(DEEP, bits((0, 11), (1, 11), (1, 10), (1, 1), (1, 9), (1, 1)), 6), NONE)))
by_hand("Huffman, but no literals", frame(A, packed(huffman(TWO, b"\1", 0), NONE), packed(huffman(b"", bits((5, 3)), 3, kind=3), NONE)))
for form in 1, 2, 3:
    by_hand(f"four streams, header {form}", frame(packed(huffman(TWO, four(bits((1, 2)), bits((2, 2)), bits((3, 2)), bits((0, 1))), 7, form=form), NONE)))
by_hand("literals with a long header", frame(packed((13 << 4 | 0b1100).to_bytes(3, "little") + A[2], NONE)))
by_hand("32514 sequences", frame(A, packed(plain(b""), sequence(0, 0, 0, count=b"\xff\2\0"))))
by_hand("three frames, for the first recent distances", b"".join(frame(packed(plain(A[2]), sequence(13, 1 if n > 1 else 0, 5, *[(n - 2, 1)] * (n > 1)))) for n in (1, 2, 3)))
by_hand("the latest distance, less 1", frame(packed(plain(A[2]), sequence(13, 3, 5, (0, 3))), packed(plain(b""), sequence(0, 1, 5, (1, 1)))))
by_hand("a copy from the edge of the window", frame(A, repeat(b"-", 1011), packed(plain(b""), sequence(0, 10, 10, (3, 10))), window=0))
# Every code for a number of literals and for a length, each with extra bits that aren't zero.
LITERALS = [0] * 16 + [1, 1, 1, 1, 2, 2, 3, 3, 4, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
LENGTHS = [0] * 32 + [1, 1, 1, 1, 2, 2, 3, 3, 4, 4, 5, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
blocks = [A]
for i, width in enumerate(LENGTHS):
    code = i if i < 36 else 0; own = LITERALS[code]; n = sum(1 << w for w in LITERALS[:code]) + (own > 0)
    blocks.append(packed(repeated(bytes([65 + i]), n), sequence(code, 3, i, (i % 8, 3), (int(width > 0), width), (int(own > 0), own))))
by_hand("every code there is", frame(*blocks))

bad_lines = []
def bad(name, error, stream, lax=False):
    "`lax` marks what the reference accepts all the same: see docs/DECISIONS.md."
    try: z.ZstdDecompressor().decompress(stream); accepted = True
    except z.ZstdError: accepted = False
    d = z.ZstdDecompressor()
    if accepted: d.decompress(stream); accepted = d.eof
    assert accepted == lax, (name, accepted)
    bad_lines.append(f"{name};{error};{stream.hex()}")

bad("half a magic number", "Truncated", MAGIC[:2])
bad("no block", "Truncated", frame())
bad("a raw block cut short", "Truncated", frame(A)[:-1])
bad("a compressed block of nothing", "Truncated", frame(packed()), lax=True)
bad("no sequence count", "Truncated", frame(packed(plain(b"a"))))
bad("four streams that are too long", "Truncated", frame(packed(huffman(TWO, struct.pack("<3H", 9, 9, 9) + b"\1", 7, form=1), NONE)))
bad("a skippable frame cut short", "Truncated", b"\x50\x2a\x4d\x18\x03\0\0\0ab")
bad("no checksum", "Truncated", frame(A, flags=4))
bad("something else", "NotZstd", b"PK\3\4 and more")
bad("the reserved flag", "Unsupported", frame(A, flags=8))
bad("a window of 4 GiB", "Unsupported", frame(A, window=0xB0))
bad("a reserved kind of block", "Unsupported", frame((3, 0, b"")))
bad("reserved bits in the table modes", "Unsupported", frame(A, packed(plain(b""), b"\1\x55\0\2\0", bits((0, 2)))))
for size in 1, 2, 4: bad(f"a dictionary number of {size} bytes", "DictionaryNeeded", frame(A, flags=size.bit_length(), extra=bytes(size - 1) + b"\1"))
bad("a size of 2^63", "OutputFull", frame(A, flags=0xC0, extra=struct.pack("<Q", 1 << 63)))
bad("a raw block over the window", "BlockTooBig", frame(repeat(b"w", 1921), window=7))
bad("literals over the window", "BlockTooBig", frame(packed(repeated(b"w", 1025), NONE), window=0))
bad("a copy over the window", "BlockTooBig", frame(A, packed(plain(b""), sequence(0, 2, 46, (0, 2), (0, 10))), window=0))
bad("literals left over that don't fit", "BlockTooBig", frame(A, packed(repeated(b"w", 1000), sequence(0, 2, 40, (0, 2), (0, 4))), window=0))
bad("weights that don't add up", "BadTable", frame(packed(huffman(b"\x82\x33\x10", b"\1", 1), NONE)))
bad("weights of nothing", "BadTable", frame(packed(huffman(b"\x81\0", b"\1", 1), NONE)))
bad("a weight of 12", "BadTable", frame(packed(huffman(b"\x80\xc0", b"\1", 1), NONE)))
bad("codes of twelve bits", "BadTable", frame(packed(huffman(b"\x81\xbb", b"\1", 1), NONE)))
bad("no two longest codes", "BadTable", frame(packed(huffman(b"\x80\x20", b"\1", 1), NONE)))
bad("weights in too large a table", "BadTable", frame(packed(huffman(b"\2\2\0", b"\1", 1), NONE)))
for name, modes, most, codes in ("literals", 0x94, 9, 36), ("offsets", 0x64, 8, 32), ("lengths", 0x58, 9, 53):
    def tables(own, modes):
        parts = [b"\0", b"\2", b"\0"]; parts[("literals", "offsets", "lengths").index(name)] = own
        return b"\1" + bytes([modes]) + b"".join(parts) + bits((0, 2))
    bad(f"a table for {name} that is too large", "BadTable", frame(A, packed(plain(b""), tables(bytes([most - 4]) + bytes(3), modes))))
    bad(f"one code too many for {name}", "BadTable", frame(A, packed(plain(b""), tables(bytes([codes]), 0x54))))
bad("no Huffman table yet", "NoEarlierTable", frame(packed(huffman(b"", b"\3", 1, kind=3), NONE)))
for name, modes in ("literals", 0xD4), ("offsets", 0x74), ("lengths", 0x5C):
    bad(f"no table for {name} yet", "NoEarlierTable", frame(A, packed(plain(b""), b"\1" + bytes([modes]) + b"\0\2", bits((0, 2)))))
bad("a Huffman stream with a bit to spare", "BadBitstream", frame(packed(huffman(TWO, bits((1, 2)), 1), NONE)))
bad("a Huffman stream that is too short", "BadBitstream", frame(packed(huffman(TWO, bits((1, 2)), 3), NONE)))
bad("a stream without its last 1", "BadBitstream", frame(packed(huffman(TWO, b"\0", 1), NONE)))
bad("no literals, but a bit to spare", "BadBitstream", frame(packed(huffman(TWO, b"\2", 0), NONE)))
bad("four streams for five literals", "BadBitstream", frame(packed(huffman(TWO, four(bits((1, 2)), bits((2, 2)), bits((1, 1)), b"\1"), 5, form=1), NONE)))
bad("four streams, one with a bit to spare", "BadBitstream", frame(packed(huffman(TWO, four(bits((1, 2)), bits((2, 3)), bits((3, 2)), bits((0, 1))), 7, form=1), NONE)))
bad("sequences with a bit to spare", "BadBitstream", frame(A, packed(plain(b""), sequence(0, 2, 0, (0, 3)))))
bad("bytes after no sequences", "BadBitstream", frame(packed(plain(b"abc"), NONE + b"\0")))
bad("too few literals", "NotEnoughLiterals", frame(A, packed(plain(b"a"), sequence(2, 2, 0, (0, 2)))))
bad("a copy from before the start", "BadDistance", frame(A, packed(plain(b""), sequence(0, 4, 0, (1, 4)))))
bad("a copy from past the window", "BadDistance", frame(A, repeat(b"-", 1012), packed(plain(b""), sequence(0, 10, 10, (4, 10))), window=0), lax=True)
bad("a copy from 2 GiB back", "BadDistance", frame(A, packed(plain(b""), sequence(0, 31, 0, (0, 31)))))
bad("a copy from 0 back", "BadDistance", frame(A, packed(plain(b""), sequence(0, 1, 0, (1, 1)))))
bad("a size that is too large", "WrongSize", frame(A, flags=0x80, extra=struct.pack("<I", 14)))
bad("a size that is too small", "WrongSize", frame(A, flags=0x80, extra=struct.pack("<I", 12)))
bad("a wrong checksum", "WrongChecksum", frame(A, flags=4) + bytes(4))

for name, all in ("streams.txt", lines), ("bad.txt", bad_lines):
    with open(os.path.join(os.path.dirname(os.path.abspath(__file__)), name), "w", newline="\n") as f: f.write("\n".join(all) + "\n")
    sizes = [len(l.split(";")[-1]) // 2 for l in all]
    assert max(sizes) <= 2048, "the Rattle twin has no room for more"
    print(f"{name}: {len(all)} streams, {sum(sizes)} bytes")
