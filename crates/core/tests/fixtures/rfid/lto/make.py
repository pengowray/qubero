"""Writes five made-up LTO cartridge memories: lto1.bin, lto2.bin, lto4.bin,
lto5.bin and lto6.bin.

Every serial number, name and count here is invented. The layouts are from the
sources in src/formats/rfid/lto.rs, and lto1.bin has the page addresses of
ECMA-319's example (tables D.24 to D.26). The page tables' and pages' CRCs are
real ones: ECMA-319, 13.2.

Run it in this folder: python3 make.py
"""

import struct

EXP = [1]
for _ in range(254):
    x = EXP[-1] << 1
    EXP.append(x ^ 0x11D if x & 0x100 else x)
LOG = {v: i for i, v in enumerate(EXP)}
GENERATOR = [201, 246, 201, 0]  # exponents of the generator's coefficients


def crc(data):
    """Reed-Solomon (N, N - 4) over GF(256)."""
    r = [0, 0, 0, 0]
    for byte in data:
        f = byte ^ r[0]
        add = [EXP[(LOG[f] + g) % 255] if f else 0 for g in GENERATOR]
        r = [r[1] ^ add[0], r[2] ^ add[1], r[3] ^ add[2], add[3]]
    return bytes(r)


# A value a real LTO-2 cartridge has: one unwritten wrap of its directory.
assert crc(b"\xff" * 8 + bytes(16)).hex() == "23dd6ccc"


def text(s, size):
    return s.encode().ljust(size)


def page(word, length, body, ends_with_crc=True):
    data = struct.pack(">HH", word, length) + body
    data = data.ljust(length - 4 * ends_with_crc, b"\0")
    data += crc(data) if ends_with_crc else b""
    assert len(data) == length, hex(word)
    return data


def table(entries, empties, end):
    data = b"".join(struct.pack(">HH", *e) for e in entries + [(0xFFE, end)] * empties + [(0xFFF, end)])
    return data + crc(data)


def head(size_kb):
    """The chip's block and the write-inhibit bytes."""
    serial = bytes.fromhex("78563412")
    check = serial[0] ^ serial[1] ^ serial[2] ^ serial[3]
    chip_type = {4: 1, 8: 2, 16: 3}[size_kb]
    return bytearray(serial + bytes([check, size_kb, 0, chip_type]) + bytes(24) + bytes([7, 1, 0, 0]))


def memory(size_kb, protected, unprotected, empties):
    out = head(size_kb)

    def add(pages, start, empties):
        entries = []
        for p in pages:
            entries.append((struct.unpack(">H", p[:2])[0], start))
            start += len(p)
        return table(entries, empties, start) + b"".join(pages)

    out += add(protected, 64, 3)
    start = len(out) + 4 * (len(unprotected) + empties + 2)
    assert start % 32 == 0
    out += add(unprotected, start, empties)
    print(size_kb, "KB, pages end at", len(out))
    return bytes(out.ljust(size_kb * 1024, b"\0"))


def cartridge(word, kind, length, date):
    return page(word, 64, text("EXAMPLE", 8) + text("EX00000042", 10) + struct.pack(">H", kind) + text(date, 8) + struct.pack(">6H", length, 9114, 7270, 22528, 48128, 5465) + bytes(4) + b"made-up data")


def media():
    return page(0x002, 64, text("EXAMPLE SERVO WRITER 7", 48))


def initialisation(kind):
    return page(0x101, 64, text("DRIVECO", 8) + text("DR00000007", 10) + struct.pack(">H6I", kind, 1000, 1694, 2527, 80000, 85860, 86554))


def write_pass():
    return page(0x102, 48, bytes(12) + struct.pack(">8I", 3, 3, 3, 2, 2, 2, 2, 2), False)


def eod():
    return page(0x104, 64, struct.pack(">II", 19, 5) + (120).to_bytes(6, "big") + (3).to_bytes(6, "big") + struct.pack(">IIHHI", 8, 1, 1, 12, 43210))


def usage(i, threads, written, read):
    return page(0x108 + i, 64, text("DRIVECO", 8) + text("DR00000007", 10) + struct.pack(">HIQQIIHHHH", 1, threads, written, read, 9, 4, 2, 1, 6, 0))


def usage_96(i, threads, written, read):
    return page(0x2108 + i, 96, text("DRIVECO", 8) + text("DR0000000000006", 16) + bytes(4) + struct.pack(">IQQIIHHHH", threads, written, read, 9, 4, 2, 1, 6, 0))


def status():
    # TapeAlert flag 20 is bit 44.
    return page(0x105, 32, struct.pack(">QIH", 1 << 44, 5, 0))


FOUR_LOADS = [(5, 100000, 50000), (2, 40000, 0), (3, 60000, 10000), (4, 80000, 20000)]


def lto1():
    sections = [struct.pack(">3I", 4, 100, 2), struct.pack(">3I", 7, 20, 1)] + [struct.pack(">3I", 0xFFFFFFFF, 0, 0)] * 94
    directory = page(0x103, 1552, struct.pack(">I8x", 1) + b"".join(s + crc(s) for s in sections), False)
    unprotected = [initialisation(1), write_pass(), directory, eod(), status()]
    unprotected += [usage(i, *load) for i, load in enumerate(FOUR_LOADS)]
    unprotected += [
        page(0x106, 384, text("DRIVECO", 8) + bytes(range(256))),
        page(0x200, 1056, b"made-up application data"),
        page(0x107, 128, bytes(4) + struct.pack(">II", 6, 18)),
    ]
    return memory(4, [cartridge(0x001, 1, 2436, "20010615"), media()], unprotected, 2)


def lto2():
    head = struct.pack(">HHII", 0x1103, 1808, 1, 0)
    wraps = [struct.pack(">6I", 19, 7, 100, 20, 2, 1)] + [b"\xff" * 8 + bytes(16)] * 63
    directory = head + crc(head) + b"".join(w + crc(w) for w in wraps)
    assert len(directory) == 1808
    unprotected = [initialisation(2), write_pass(), directory, eod(), status()]
    unprotected += [usage(i, *load) for i, load in enumerate(FOUR_LOADS)]
    unprotected += [page(0x106, 384, text("DRIVECO", 8)), page(0x107, 128, b""), page(0x200, 1056, b"")]
    return memory(4, [cartridge(0x1001, 2, 2436, "20040229"), media()], unprotected, 2)


def lto4():
    """A cartridge that was never loaded. The page tables have the shape of a
    real LTO-4 cartridge's: two pad pages in the first, and in the second a pad
    entry and then empty entries, all with the address after the table. The CRC
    of the second table does not cover its pad entry."""
    out = head(8)
    out += table([(0x1001, 64), (0xFFC, 128), (0xFFC, 192)], 2, 256)
    out += cartridge(0x1001, 8, 3280, "20100102") + bytes(128)
    # The CRC is over the entries after the first, as on the real cartridge.
    out += struct.pack(">HH", 0xFFC, 352) + table([], 21, 352)
    assert len(out) == 352
    return bytes(out.ljust(8192, b"\0"))


def lto5():
    """The last blocks that the Proxmark3 client reads, 94 of a type 2 chip and
    100 of a type 1 chip, each end 32 bytes into a usage information page."""
    unprotected = [initialisation(0x10), write_pass(), page(0x1106, 2640, text("DRIVECO", 8))]
    unprotected += [usage_96(i, *load) for i, load in enumerate(FOUR_LOADS)]
    return memory(8, [cartridge(0x1001, 0x10, 3384, "20110203"), media()], unprotected, 7)


def lto6():
    """Pages 0x120 and 0x121 are invented: pages with ids that nothing names."""
    unprotected = [initialisation(0x20), page(0x2105, 64, bytes(8) + struct.pack(">I", 5))]
    unprotected += [usage_96(i, *load) for i, load in enumerate(FOUR_LOADS)]
    unprotected += [page(0x1106, 4096, text("DRIVECO", 8)), page(0x200, 1056, b""), page(0x120, 3008, b"invented"), page(0x121, 64, b"invented")]
    return memory(16, [cartridge(0x1001, 0x2020, 3384, "20130102"), media()], unprotected, 4)


for name, data in (("lto1", lto1()), ("lto2", lto2()), ("lto4", lto4()), ("lto5", lto5()), ("lto6", lto6())):
    open(name + ".bin", "wb").write(data)
