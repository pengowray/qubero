"""Write what independent readers make of radio telescope files, for the
templates to be checked against.

    python3 -I tools/radio_reference.py OUT.tsv [--root DIR] FILE [FILE ...]

One line a fact, four columns separated by tabs: what kind of fact, the file,
where in it, and the value. A file is named by its path under `--root` when
that is given, and by its own name when it is not. `crates/core/tests/radio_real.rs`
reads each fact through a template and has to say the same.

Which reader a file gets is told from its name:

- `.sf`, PSRFITS search mode. The cards are astropy's. The rows are read with
  numpy at `data offset + row * NAXIS1`, and a row's samples are unpacked with
  astropy's own bit-column unpacking for 1-bit data (`_unwrapx`, top bit
  first) and with shifts for wider samples. astropy's table reader is not
  used for the rows: it sizes a `393216X` column by its `TDIMn` card as
  393,216 bytes, against the 49,152 the column has, and refuses the table.
  A row's samples are in the order the PSRFITS definition gives: time
  sample slowest, then polarisation, then channel fastest. For 8-bit data
  with more than one polarisation that order is checked two other ways
  before anything is written: the samples are compared with astropy's table
  reader shaped as `(NSBLK, NPOL, NCHAN)`, the way space-eels' `uwl_search.py`
  reads them, and, for `AABBCRCI`, the totals of AA and BB over all channels
  have to rise and fall together over the row's time samples, and unlike CR
  and CI (see `check_order`). An 8-bit sample is
  signed when `SIGNINT` is 1, and unsigned otherwise.
    - `card`, at `HDU,KEYWORD`: the card's value as text.
    - `rows`, at `HDU`: how many rows the table has.
    - `float`, at `HDU,row,column,index`: one number of a float column.
    - `sample`, at `HDU,row,index`: one sample of the row's DATA cell, counted
      from the first sample of the row.
    - `sum`, at `HDU,row,first,count`: the sum of `count` samples from `first`.
      With more than one polarisation, each polarisation of the first and the
      last time sample is summed on its own as well.
    - `shape`, at `HDU`: the table the samples are, as the columns of a time
      sample, the polarisations, and the polarisation names `POL_TYPE` gives,
      separated by commas. The names are the ones the PSRFITS definition
      lists for a `POL_TYPE` whose length matches `NPOL`; none otherwise.
- `.fil`, a SIGPROC filterbank. Read with numpy and `struct`, from the
  header layout sigproc documents (keyword strings, each a little-endian u32
  length and its bytes, and a value whose type the keyword fixes). No third
  party filterbank reader was at hand. Where an `.h5` of the same name is
  beside it, the HDF5 copy Breakthrough Listen writes of the same header, its
  attributes are read with h5py as a second reference.
    - `key`, at `index,keyword`: the header record at that index, and its
      value as text. A string's value is its text; a mark has none.
    - `h5key`, at `keyword`: the value of that keyword as the HDF5 copy's
      attribute says it.
    - `data`, at `samples`: where the samples start, how many values a time
      sample has, and how many whole time samples there are, separated by
      commas.
    - `value`, at `index`: one value of the samples, counted from the first.
    - `sum`, at `first,count`: the sum of `count` values from `first`.
- `.raw`, GUPPI raw voltages. Read with numpy, from the GUPPI block layout:
  80-byte cards to an `END` card, the header padded to 512 bytes when
  `DIRECTIO` is 1, then `BLOCSIZE` bytes, channel by channel, each time
  sample `NPOL` values of `NBITS`, the first value in the top bits of a byte.
    - `block`, at `block`: where the block starts, how many cards its header
      has with `END`, where its data starts and how many bytes of data the
      file has for it, separated by commas.
    - `card`, at `block,KEYWORD`: a card's value as text, quotes taken off.
    - `sample`, at `block,channel,index`: one value of a channel, counted
      from the channel's first.
    - `sum`, at `block,channel,first,count`: the sum of `count` values.
- `.h5`, a filterbank in HDF5. Read with h5py and hdf5plugin.
    - `filter`, at the dataset: its filters as `id:client data`, one per
      filter, separated by `;`.
    - `chunk`, at `dataset,index`: where the chunk is in the file, how many
      bytes it is there, how many it unpacks to, the 64-bit FNV-1a hash of
      the unpacked bytes in hex, and its first four elements, separated by
      commas.
- `.vdif`, VDIF frames. Read with numpy from the VDIF specification 1.1.1:
  each header word little-endian, each field counted from bit 0, samples
  packed from bit 0 of each word up. The time is astropy's.
    - `frame`, at `frame`: where the frame starts, how long its header is,
      and how many bytes of the file it takes, separated by commas.
    - `field`, at `frame,name`: a header field, with `channels`,
      `frame_bytes` and `bits_per_sample` as numbers rather than as stored.
    - `time`, at `frame`: the UTC second the frame is in, as a Unix time.
    - `ext`, at `frame,name`: a field of words 4 to 7, for EDV 1 and 3.
    - `shape`, at `frame`: values in a complete sample and whole complete
      samples, or `words`, how many words and how many values a word.
    - `sample`, at `frame,index`, and `sum`, at `frame,first,count`: codes of
      the data array, counted from its first.
    - `word`, at `frame,word,index`: a value of a width that is not a power
      of two, inside its word.
    - `tail`, at the offset: bytes after the last frame too few for a header.
- `.dada`, PSRDADA. The header text to its first NUL byte, read line by line;
  the samples where baseband's DADA reader lays them out (8-bit signed, one
  channel), read with numpy.
    - `key`, at `line,KEY`: the first word after the key on that line.
    - `data`, at `start`: where the data starts and how many bytes it is.
    - `shape`, at `samples`: values in a time sample and whole time samples,
      or `bytes` where the header does not lay them out.
    - `rate`, at `samples`: time samples a second, from `TSAMP` in
      microseconds.
    - `sample`, at `index`, and `sum`, at `first,count`.
    - For a MeerKAT MKBF file, whose data is heaps of 256 complex samples
      (baseband's `MKBFPayload`): `heaps`, at `shape`, the whole heaps,
      polarisations, channels, samples and parts; `heapsample`, at
      `heap,polarisation,channel,sample`, real and imaginary; `heapsum`, at
      `heap,polarisation,channel`, the sum of each over the 256; and
      `heaprate`, samples a second.
"""

import argparse
import os
import sys

import numpy as np

sys.dont_write_bytecode = True


def fnv1a(data):
    """The 64-bit FNV-1a hash, which the test can work out without a crate."""
    h = 0xCBF29CE484222325
    for b in bytes(data):
        h = ((h ^ b) * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return h


def spread(n, most):
    """Up to `most` indexes of `n`, the two ends always among them."""
    if n <= most:
        return list(range(n))
    picks = {0, 1, n - 2, n - 1}
    rng = np.random.default_rng(n)
    picks.update(int(i) for i in rng.integers(0, n, most - len(picks)))
    return sorted(picks)


# ---------------------------------------------------------------- PSRFITS

SEARCH_CARDS = ["NBITS", "NCHAN", "NPOL", "NSBLK", "TBIN", "CHAN_BW", "NAXIS1", "NAXIS2", "POL_TYPE", "ZERO_OFF",
                "SIGNINT", "NSUBOFFS"]
# The polarisation products of each POL_TYPE the PSRFITS definition gives.
POL_NAMES = {"AA+BB": ["AA+BB"], "AABB": ["AA", "BB"], "AABBCRCI": ["AA", "BB", "CR", "CI"], "IQUV": ["I", "Q", "U", "V"]}
PRIMARY_CARDS = ["FITSTYPE", "OBS_MODE", "BACKEND", "OBSFREQ", "OBSBW", "OBSNCHAN", "IBEAM", "TELESCOP"]


def psrfits(path, name, out):
    from astropy.io import fits
    from astropy.io.fits.column import _unwrapx

    with fits.open(path, memmap=True) as hdus:
        for key in PRIMARY_CARDS:
            if key in hdus[0].header:
                out("card", name, f"0,{key}", str(hdus[0].header[key]).strip())
        index = [h.name for h in hdus].index("SUBINT")
        sub = hdus[index]
        head = sub.header
        for key in SEARCH_CARDS:
            if key in head:
                out("card", name, f"{index},{key}", str(head[key]).strip())
        offset, width, rows = sub._data_offset, head["NAXIS1"], head["NAXIS2"]
        nbits, per_sample = head["NBITS"], head["NCHAN"] * head["NPOL"]
        nchan, npol, nsblk = head["NCHAN"], head["NPOL"], head["NSBLK"]
        per_row = nsblk * per_sample
        columns = [(head[f"TTYPE{i}"].strip(), head[f"TFORM{i}"].strip()) for i in range(1, head["TFIELDS"] + 1)]
        pol_type = str(head.get("POL_TYPE", "")).strip()
        signed = nbits == 8 and str(head.get("SIGNINT", "0")).strip() == "1"
        # The second reading of the order: astropy's table reader, shaped the
        # way uwl_search.py shapes it. Only for byte columns, which it reads.
        by_astropy = {}
        if nbits == 8 and npol > 1:
            by_astropy = {r: np.asarray(sub.data["DATA"][r]).reshape(nsblk, npol, nchan) for r in spread(rows, 12)}
    out("rows", name, str(index), rows)
    names = POL_NAMES.get(pol_type, [])
    out("shape", name, str(index), ",".join(str(x) for x in [per_sample, npol] + (names if len(names) == npol else [])))
    data_bytes = per_row * nbits // 8
    table = np.memmap(path, dtype=np.uint8, mode="r", offset=offset, shape=(rows, width))
    # Where each column starts in a row, from the TFORMn cards.
    widths = {"D": 8, "E": 4, "B": 1, "I": 2, "J": 4, "K": 8, "A": 1, "L": 1}
    starts, at = {}, 0
    for i, (ttype, form) in enumerate(columns):
        digits = "".join(c for c in form if c.isdigit()) or "1"
        code = form[len(digits) if form[0].isdigit() else 0]
        size = (int(digits) + 7) // 8 if code == "X" else int(digits) * widths[code]
        starts[ttype] = (i, at, code, int(digits))
        at += size
    assert at == width, (at, width)
    assert starts["DATA"][1] + data_bytes == width
    for row in spread(rows, 12):
        raw = np.array(table[row])
        for ttype in ("TSUBINT", "OFFS_SUB", "DAT_FREQ", "DAT_WTS", "DAT_SCL"):
            col, start, code, repeat = starts[ttype]
            kind = ">f8" if code == "D" else ">f4"
            values = raw[start:start + repeat * widths[code]].view(kind)
            for i in sorted({0, repeat - 1}):
                out("float", name, f"{index},{row},{col},{i}", repr(float(values[i])))
        packed = raw[starts["DATA"][1]:]
        if nbits == 1:
            bits = np.zeros((1, per_row), dtype=bool)
            _unwrapx(packed.reshape(1, -1), bits, per_row)
            samples = bits[0].astype(np.uint8)
        elif nbits == 8:
            samples = packed.view(np.int8) if signed else packed
        else:
            per_byte = 8 // nbits
            shifts = np.array([8 - nbits * (i + 1) for i in range(per_byte)], dtype=np.uint8)
            samples = ((packed[:, None] >> shifts) & ((1 << nbits) - 1)).reshape(-1)
        assert len(samples) == per_row
        for i in spread(per_row, 160):
            out("sample", name, f"{index},{row},{i}", int(samples[i]))
        # The whole of the first and the last time sample, and a run across a
        # byte boundary in the middle.
        for first, count in ((0, per_sample), (per_row - per_sample, per_sample), (per_row // 2 - 3, 64)):
            out("sum", name, f"{index},{row},{first},{count}", int(samples[first:first + count].sum(dtype=np.int64)))
        if npol > 1:
            # Each polarisation of a few time samples: its first, second,
            # middle and last channel, and the sum of all its channels.
            for t in sorted({0, nsblk // 2, nsblk - 1}):
                for p in range(npol):
                    first = (t * npol + p) * nchan
                    for c in sorted({0, 1, nchan // 2, nchan - 1}):
                        out("sample", name, f"{index},{row},{first + c}", int(samples[first + c]))
                    if t in (0, nsblk - 1):
                        out("sum", name, f"{index},{row},{first},{nchan}", int(samples[first:first + nchan].sum(dtype=np.int64)))
        if row in by_astropy:
            check_order(name, row, samples, by_astropy[row], raw, starts, head)


def check_order(name, row, samples, by_astropy, raw, starts, head):
    """Stop unless the row's samples are where two other readings put them.

    The first is astropy's table reader, shaped `(NSBLK, NPOL, NCHAN)` as
    space-eels' `uwl_search.py` shapes it.

    The second needs no reader. Sum each product over all its channels, for
    each time sample. AA and BB see the same changes in gain and the same
    broadband interference, so their totals rise and fall together, and CR
    and CI do not follow them in the same way. In the UWL file's first row
    the totals of AA and BB correlate at 0.69, and AA with CR at -0.37. Read
    in any other order, each "product" is a mix of all four and every pair
    correlates alike: 0.58, 0.57 and 0.61 with the polarisation fastest.

    The radiometer equation, which uwl_search.py's noise matched (0.0628
    against 0.0625), is printed as well, but it does not settle the order:
    every product is stored with the same spread of levels, so the other
    orders give 0.0629 and 0.0606 against 0.0631."""
    nchan, npol, nsblk = head["NCHAN"], head["NPOL"], head["NSBLK"]
    shaped = samples.reshape(nsblk, npol, nchan)
    if not np.array_equal(shaped.astype(np.int64), by_astropy.astype(np.int64)):
        sys.exit(f"{name} row {row}: the samples are not where astropy's table reader puts them")
    print(f"{name} row {row}: the samples agree with astropy's table reader shaped (NSBLK, NPOL, NCHAN)")
    # Too few time samples to measure anything over.
    if str(head.get("POL_TYPE", "")).strip() != "AABBCRCI" or nsblk < 64:
        return
    totals = np.corrcoef(shaped.astype(np.float64).sum(axis=2).T)
    alike, unlike = totals[0, 1], max(abs(totals[0, 2]), abs(totals[0, 3]))
    print(f"{name} row {row}: totals over channels correlate AA with BB {alike:.3f}, AA with CR {totals[0, 2]:.3f}, "
          f"AA with CI {totals[0, 3]:.3f}")
    if not (alike > 0.5 and alike - unlike > 0.2):
        sys.exit(f"{name} row {row}: AA and BB do not behave alike, so the products are not where they were read")

    def floats(ttype):
        _, start, _, repeat = starts[ttype]
        return raw[start:start + repeat * 4].view(">f4").astype(np.float64)

    scl = floats("DAT_SCL").reshape(npol, nchan)[:2]
    off = floats("DAT_OFFS").reshape(npol, nchan)[:2]
    zero = abs(float(head.get("ZERO_OFF") or 0.0))
    power = ((shaped[:, :2].astype(np.float64) - zero) * scl + off).sum(axis=1)
    level = np.median(power, axis=0)
    width = np.median(np.abs(power - level), axis=0) * 1.4826
    good = level > 0
    ratio = float(np.median(width[good] / level[good]))
    want = 1 / np.sqrt(2 * abs(float(head["CHAN_BW"])) * 1e6 * float(head["TBIN"]))
    print(f"{name} row {row}: AA + BB spread / level {ratio:.4f}, radiometer {want:.4f} (not a test of order)")


# ------------------------------------------------------------------- HDF5

def h5(path, name, out):
    import h5py
    import hdf5plugin  # noqa: F401, registers the bitshuffle filter

    with h5py.File(path, "r") as f:
        d = f["data"]
        plist = d.id.get_create_plist()
        filters = [plist.get_filter(i) for i in range(plist.get_nfilters())]
        out("filter", name, "data", ";".join(f"{fid}:{','.join(str(c) for c in cd)}" for fid, _, cd, _ in filters))
        for i in spread(d.id.get_num_chunks(), 16):
            info = d.id.get_chunk_info(i)
            elements = d[tuple(slice(o, o + c) for o, c in zip(info.chunk_offset, d.chunks))]
            # A chunk at the edge of the dataset is stored whole, and h5py
            # does not say what the part past the edge holds.
            if elements.shape != d.chunks:
                continue
            unpacked = elements.tobytes()
            first = ",".join(repr(x.item()) for x in elements.reshape(-1)[:4])
            out("chunk", name, f"data,{i}", f"{info.byte_offset},{info.size},{len(unpacked)},{fnv1a(unpacked):016x},{first}")


# ----------------------------------------------------------------- SIGPROC

FIL_INTS = {"telescope_id", "machine_id", "data_type", "nchans", "nbits", "nifs", "nbeams", "ibeam", "nsamples",
            "barycentric", "pulsarcentric", "nbins"}
FIL_DOUBLES = {"tstart", "tsamp", "fch1", "foff", "src_raj", "src_dej", "az_start", "za_start", "refdm", "period",
               "fchannel"}
FIL_STRINGS = {"source_name", "rawdatafile"}
FIL_MARKS = {"HEADER_START", "HEADER_END", "FREQUENCY_START", "FREQUENCY_END"}


def fil_header(buf):
    """The header's records as (keyword, value), and where the samples start."""
    import struct

    at, records = 0, []

    def string():
        nonlocal at
        (n,) = struct.unpack_from("<I", buf, at)
        text = bytes(buf[at + 4:at + 4 + n]).decode("ascii")
        at += 4 + n
        return text

    while True:
        key = string()
        if key in FIL_MARKS:
            value = None
        elif key in FIL_INTS:
            (value,) = struct.unpack_from("<i", buf, at)
            at += 4
        elif key in FIL_DOUBLES:
            (value,) = struct.unpack_from("<d", buf, at)
            at += 8
        elif key in FIL_STRINGS:
            value = string()
        elif key == "signed":
            value = buf[at]
            at += 1
        else:
            sys.exit(f"unknown keyword {key!r}")
        records.append((key, value))
        if key == "HEADER_END":
            return records, at


def fil(path, name, out):
    raw = np.fromfile(path, dtype=np.uint8)
    records, start = fil_header(raw)
    for i, (key, value) in enumerate(records):
        out("key", name, f"{i},{key}", "" if value is None else repr(value) if isinstance(value, float) else value)
    head = dict(records)
    per_sample = head["nchans"] * head.get("nifs", 1)
    nbits = head["nbits"]
    kind = {32: "<f4", 16: "<u2", 8: "<i1" if head.get("signed") == 1 else "<u1"}[nbits]
    row_bytes = per_sample * nbits // 8
    rows = (len(raw) - start) // row_bytes
    values = raw[start:start + rows * row_bytes].view(kind)
    out("data", name, "samples", f"{start},{per_sample},{rows}")
    for i in spread(len(values), 200):
        v = values[i].item()
        out("value", name, str(i), repr(v) if isinstance(v, float) else v)
    for first, count in ((0, min(per_sample, 4096, len(values))), (max(0, len(values) - 4096), min(len(values), 4096))):
        if count:
            total = float(np.sum(values[first:first + count], dtype=np.float64)) if kind == "<f4" else int(values[first:first + count].sum(dtype=np.int64))
            out("sum", name, f"{first},{count}", repr(total) if isinstance(total, float) else total)
    twin = os.path.splitext(path)[0] + ".h5"
    if os.path.exists(twin):
        import h5py

        with h5py.File(twin, "r") as f:
            for key, value in sorted(f["data"].attrs.items()):
                if key == "DIMENSION_LABELS":
                    continue
                value = value.item() if hasattr(value, "item") else value
                out("h5key", name, key, repr(value) if isinstance(value, float) else value)


# ------------------------------------------------------------------- GUPPI

def guppi(path, name, out):
    raw = np.memmap(path, dtype=np.uint8, mode="r")
    at, index = 0, 0
    while at < len(raw):
        cards, n = {}, 0
        while True:
            card = bytes(raw[at + 80 * n:at + 80 * (n + 1)]).decode("ascii")
            n += 1
            if card[:8] == "END     ":
                break
            if card[8:10] == "= ":
                cards[card[:8].strip()] = card[10:].split("/")[0].strip().strip("'").strip()
        header = 80 * n
        if int(cards.get("DIRECTIO", "0")) != 0:
            header = -(-header // 512) * 512
        blocsize = int(cards["BLOCSIZE"])
        data = raw[at + header:at + header + blocsize]
        out("block", name, str(index), f"{at},{n},{at + header},{len(data)}")
        for key in ("BLOCSIZE", "OBSNCHAN", "NPOL", "NBITS", "TBIN", "CHAN_BW", "OBSFREQ", "DIRECTIO", "PKTIDX", "SRC_NAME"):
            if key in cards:
                out("card", name, f"{index},{key}", cards[key])
        nchan, nbits = int(cards["OBSNCHAN"]), int(cards["NBITS"])
        per_channel = blocsize // nchan
        for c in sorted({0, 1, nchan // 2, nchan - 1}):
            chunk = np.array(data[c * per_channel:(c + 1) * per_channel])
            if nbits == 8:
                values = chunk.view(np.int8).astype(np.int64)
            else:
                per_byte = 8 // nbits
                shifts = np.array([8 - nbits * (i + 1) for i in range(per_byte)], dtype=np.uint8)
                values = ((chunk[:, None] >> shifts) & ((1 << nbits) - 1)).reshape(-1).astype(np.int64)
            if len(values) == 0:
                continue
            for i in spread(len(values), 40):
                out("sample", name, f"{index},{c},{i}", int(values[i]))
            for first, count in ((0, min(len(values), 4096)), (len(values) // 2, min(len(values) - len(values) // 2, 4096))):
                out("sum", name, f"{index},{c},{first},{count}", int(values[first:first + count].sum()))
        pad = 0
        if int(cards.get("DIRECTIO", "0")) != 0:
            pad = -blocsize % 512
        at += header + blocsize + pad
        index += 1


# -------------------------------------------------------------------- VDIF

VDIF_FIELDS = ["seconds", "legacy", "invalid", "ref_epoch", "frame_nr", "version", "channels", "frame_bytes",
               "bits_per_sample", "complex", "thread_id", "station_id"]


def vdif_header(words):
    """The fields of words 0 to 3, as the VDIF specification 1.1.1 places
    them, counted from bit 0 of each little-endian word."""
    w0, w1, w2, w3 = (int(w) for w in words[:4])
    return {
        "seconds": w0 & 0x3FFFFFFF, "legacy": w0 >> 30 & 1, "invalid": w0 >> 31,
        "frame_nr": w1 & 0xFFFFFF, "ref_epoch": w1 >> 24 & 0x3F,
        "frame_bytes": (w2 & 0xFFFFFF) * 8, "channels": 1 << (w2 >> 24 & 0x1F), "version": w2 >> 29,
        "station_id": w3 & 0xFFFF, "thread_id": w3 >> 16 & 0x3FF, "bits_per_sample": (w3 >> 26 & 0x1F) + 1,
        "complex": w3 >> 31,
    }


def vdif_time(epoch, seconds):
    """The UTC second a frame is in, as a Unix time, by astropy: the
    reference epoch (half-years from 2000) on TAI, plus the seconds, which
    count leap seconds."""
    from astropy.time import Time
    import astropy.units as u

    start = Time(f"{2000 + epoch // 2}-{1 if epoch % 2 == 0 else 7:02d}-01T00:00:00", scale="utc")
    return int(round((start.tai + seconds * u.s).utc.unix))


def vdif_extended(w):
    """Words 4 to 7 of EDV 1 and 3, as the NICT and VLBA descriptions on
    vlbi.org place them."""
    w4, w5, w6, w7 = (int(x) for x in w[4:8])
    rate = (w4 & 0x7FFFFF) * (1_000_000 if w4 >> 23 & 1 else 1_000)
    fields = {"edv": w4 >> 24, "sample_rate_hz": rate, "sync_pattern": w5}
    if w4 >> 24 == 3:
        fields.update({"loif_tuning": w6, "personality": w7 & 0xFF, "minor_rev": w7 >> 8 & 0xF, "major_rev": w7 >> 12 & 0xF,
                       "sideband": w7 >> 16 & 1, "subband": w7 >> 17 & 7, "if_nr": w7 >> 20 & 0xF, "dbe_unit": w7 >> 24 & 0xF})
    return fields


def vdif_codes(data, bits, complex_, channels):
    """The codes of a data array whose samples are a power of two wide, low
    bits of each byte first (the same as low bits of each little-endian word
    first), cut to whole complete samples."""
    per = channels * (2 if complex_ else 1)
    if bits == 32:
        codes = np.frombuffer(bytes(data[:len(data) // 4 * 4]), "<u4").astype(np.int64)
    elif bits == 16:
        codes = np.frombuffer(bytes(data[:len(data) // 2 * 2]), "<u2").astype(np.int64)
    else:
        shifts = np.arange(0, 8, bits, dtype=np.uint8)
        codes = ((np.asarray(data)[:, None] >> shifts) & ((1 << bits) - 1)).reshape(-1).astype(np.int64)
    rows = len(data) * 8 // (per * bits)
    return codes[:rows * per], per, rows


def vdif_words(data, bits, complex_):
    """A data array of one channel at a width that is not a power of two: in
    each word, as many values as fit (whole pairs of them for complex data,
    or one part a word when a pair does not fit), from bit 0 up."""
    per_word = 32 // bits if not complex_ else 2 * (32 // (2 * bits)) if 2 * bits <= 32 else 1
    words = np.frombuffer(bytes(data[:len(data) // 4 * 4]), "<u4").astype(np.int64)
    return [[int(w) >> (k * bits) & ((1 << bits) - 1) for k in range(per_word)] for w in words], per_word


def vdif(path, name, out):
    raw = np.fromfile(path, dtype=np.uint8)
    at, index = 0, 0
    while len(raw) - at >= 16:
        head = bytes(raw[at:at + 32]).ljust(32, b"\0")
        words = np.frombuffer(head, "<u4")
        fields = vdif_header(words)
        header = 16 if fields["legacy"] or len(raw) - at < 32 else 32
        size = min(max(fields["frame_bytes"], header), len(raw) - at)
        out("frame", name, str(index), f"{at},{header},{size}")
        for key in VDIF_FIELDS:
            out("field", name, f"{index},{key}", fields[key])
        out("time", name, str(index), vdif_time(fields["ref_epoch"], fields["seconds"]))
        if header == 32 and int(words[4]) >> 24 in (1, 3):
            for key, value in vdif_extended(words).items():
                out("ext", name, f"{index},{key}", value)
        data = raw[at + header:at + size]
        bits, complex_, channels = fields["bits_per_sample"], fields["complex"], fields["channels"]
        if bits & (bits - 1) == 0:
            codes, per, rows = vdif_codes(data, bits, complex_, channels)
            out("shape", name, str(index), f"{per},{rows}")
            for i in spread(len(codes), 40):
                out("sample", name, f"{index},{i}", int(codes[i]))
            for first, count in ((0, min(len(codes), 4096)), (max(0, len(codes) - 4096), min(len(codes), 4096))):
                if count:
                    out("sum", name, f"{index},{first},{count}", int(codes[first:first + count].sum()))
        elif channels == 1:
            values, per_word = vdif_words(data, bits, complex_)
            out("shape", name, str(index), f"words,{len(values)},{per_word}")
            for w in spread(len(values), 6):
                for k, v in enumerate(values[w]):
                    out("word", name, f"{index},{w},{k}", v)
        else:
            out("shape", name, str(index), f"words,{len(data) // 4},1")
        at += size
        index += 1
    if at < len(raw):
        out("tail", name, str(at), len(raw) - at)


# ----------------------------------------------------------------- PSRDADA

DADA_ORDERS = {"", "TP", "TFP", "FTP", "TPF"}


def dada(path, name, out):
    """A PSRDADA file: the header text to its first NUL, each line's first two
    words (the second stopping at a `#`), and the samples where baseband's
    DADA reader lays them out: 8-bit signed, one channel, each time sample
    every polarisation, real then imaginary when NDIM is 2."""
    import re

    raw = open(path, "rb").read()
    end = raw.find(b"\0")
    text = raw[:end if end >= 0 else len(raw)]
    lines = text.split(b"\n")
    if lines and lines[-1] == b"":
        lines.pop()
    keys = {}
    for i, line in enumerate(lines):
        if line.startswith(b"#") or line == b"":
            continue
        key, value = re.match(rb"[ \t\r]*([^ \t\r\n#]*)[ \t\r]*([^ \t\r\n#]*)", line).groups()
        key, value = key.decode("ascii"), value.decode("ascii")
        out("key", name, f"{i},{key}", value)
        keys.setdefault(key, value)

    def number(key):
        try:
            return int(float(keys.get(key, "0")))
        except ValueError:
            return 0

    start = min(max(number("HDR_SIZE") or 4096, len(text)), len(raw))
    out("data", name, "start", f"{start},{len(raw) - start}")
    laid_out = (keys.get("NBIT") == "8" and keys.get("NCHAN") == "1" and keys.get("NPOL") in ("1", "2", "3", "4")
                and keys.get("NDIM") in ("1", "2") and keys.get("INSTRUMENT") != "MKBF" and "MWAX_SUB_VER" not in keys
                and keys.get("ORDER", "") in DADA_ORDERS)
    if keys.get("INSTRUMENT") == "MKBF":
        # baseband's MKBFPayload: (heap, polarisation, channel, 256 samples),
        # each sample a signed real byte and then an imaginary one.
        shape = (number("NPOL"), number("NCHAN"), 256, 2)
        size = int(np.prod(shape))
        if not (keys.get("NBIT") == "8" and keys.get("NDIM") == "2" and size and number("RESOLUTION") == size):
            out("shape", name, "samples", "bytes")
            return
        count = (len(raw) - start) // size
        heaps = np.frombuffer(raw[start:start + count * size], np.int8).astype(np.int64).reshape(count, *shape)
        out("heaps", name, "shape", ",".join(str(n) for n in heaps.shape))
        out("heaprate", name, "0,0,0", repr(1e6 / float(keys["TSAMP"])))
        for i in spread(count * shape[0] * shape[1], 60):
            h, p, c = (int(n) for n in np.unravel_index(i, heaps.shape[:3]))
            for t in (0, int(i) % 255 + 1):
                out("heapsample", name, f"{h},{p},{c},{t}", ",".join(str(int(v)) for v in heaps[h, p, c, t]))
            out("heapsum", name, f"{h},{p},{c}", ",".join(str(int(v)) for v in heaps[h, p, c].sum(axis=0)))
        return
    if not laid_out:
        out("shape", name, "samples", "bytes")
        return
    per = number("NPOL") * number("NDIM")
    rows = (len(raw) - start) // per
    values = np.frombuffer(raw[start:start + rows * per], np.int8).astype(np.int64)
    out("shape", name, "samples", f"{per},{rows}")
    out("rate", name, "samples", repr(1e6 / float(keys["TSAMP"])))
    for i in spread(len(values), 200):
        out("sample", name, str(i), int(values[i]))
    for first, count in ((0, min(len(values), 4096)), (max(0, len(values) - 4096), min(len(values), 4096))):
        if count:
            out("sum", name, f"{first},{count}", int(values[first:first + count].sum()))


# ------------------------------------------------------------------- main

READERS = {".sf": psrfits, ".h5": h5, ".fil": fil, ".raw": guppi, ".vdif": vdif, ".dada": dada}


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("out")
    ap.add_argument("--root")
    ap.add_argument("files", nargs="+")
    args = ap.parse_args()
    lines = ["# kind\tfile\twhere\tvalue"]

    def out(kind, name, where, value):
        lines.append(f"{kind}\t{name}\t{where}\t{value}")

    for path in args.files:
        name = os.path.relpath(path, args.root).replace(os.sep, "/") if args.root else os.path.basename(path)
        reader = READERS.get(os.path.splitext(path)[1])
        if reader is None:
            sys.exit(f"{path}: no reader for this kind of file")
        before = len(lines)
        reader(path, name, out)
        print(f"{name}: {len(lines) - before} facts")
    with open(args.out, "w", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
