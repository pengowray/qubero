"""Cut a PSRFITS search-mode file down to the first rows of its SUBINT table.

    python3 -I tools/psrfits_first_rows.py SOURCE.sf OUT.sf [ROWS]

ROWS is 1 when left out. The cut keeps every header unit before SUBINT as it
is, the SUBINT header with its NAXIS2 card set to ROWS, the first ROWS rows,
and zeros to pad the data to a 2880-byte block. Nothing else changes: NSTOT
still counts the samples of the whole observation. The result is a valid FITS
file that any PSRFITS reader opens.

Made for `qubero2-extras/radio`, whose test (`radio_real`) reads each whole
file into memory: the Parkes UWL file `uwl_190429_134742_11.sf` is 12.3 GB,
and its first row is 54,820,800 bytes as a file of its own.

    python3 -I tools/psrfits_first_rows.py \\
        ../space-eels/data/uwl/proxima_190429/uwl_190429_134742_11.sf \\
        ../qubero2-extras/radio/uwl_190429_134742_11-1row.sf

The same cut as `psrfits_cut` in the sample collection's
`tools/make_radio_samples.py`, read a block at a time so the source can be
any size.
"""

import sys

BLOCK = 2880


def units(f):
    """Each unit of a FITS file up to and including SUBINT: where its header
    starts, how long the header is, and its cards by keyword."""
    out, at = [], 0
    while True:
        f.seek(at)
        cards, size = {}, 0
        while True:
            block = f.read(BLOCK)
            if len(block) < BLOCK:
                sys.exit("the file ends inside a header")
            size += BLOCK
            done = False
            for i in range(0, BLOCK, 80):
                card = block[i:i + 80].decode("latin-1")
                if card.startswith("END     "):
                    done = True
                    break
                if card[8:10] == "= ":
                    cards[card[:8].strip()] = card[10:].split("/")[0].strip()
            if done:
                break
        out.append({"at": at, "header": size, "cards": cards})
        if cards.get("EXTNAME", "").strip("' ") == "SUBINT":
            return out
        data = 0 if cards.get("NAXIS", "0") == "0" else int(cards["NAXIS1"]) * int(cards["NAXIS2"]) + int(cards.get("PCOUNT", "0"))
        at += size + (data + BLOCK - 1) // BLOCK * BLOCK


def main():
    if len(sys.argv) not in (3, 4):
        sys.exit(__doc__)
    src, dst = sys.argv[1], sys.argv[2]
    rows = int(sys.argv[3]) if len(sys.argv) == 4 else 1
    with open(src, "rb") as f:
        sub = units(f)[-1]
        if int(sub["cards"].get("PCOUNT", "0")) != 0:
            sys.exit("SUBINT has a heap, which this cut would drop")
        width, have = int(sub["cards"]["NAXIS1"]), int(sub["cards"]["NAXIS2"])
        if rows > have:
            sys.exit(f"SUBINT has {have} rows")
        f.seek(0)
        head = bytearray(f.read(sub["at"] + sub["header"]))
        for i in range(sub["at"], len(head), 80):
            if head[i:i + 8] == b"NAXIS2  ":
                head[i:i + 80] = f"NAXIS2  = {rows:20} / Number of rows in table (NSUBINT)".ljust(80).encode("ascii")
                break
        else:
            sys.exit("no NAXIS2 card in the SUBINT header")
        with open(dst, "wb") as out:
            out.write(head)
            left = width * rows
            while left:
                chunk = f.read(min(left, 1 << 24))
                if not chunk:
                    sys.exit("the file ends inside the rows")
                out.write(chunk)
                left -= len(chunk)
            out.write(bytes(-(width * rows) % BLOCK))
    print(f"{dst}: {len(head) + width * rows + (-(width * rows) % BLOCK)} bytes")


if __name__ == "__main__":
    main()
