"""Write what an independent reader makes of PRESTO's files, for the templates
to be checked against.

    python3 -I tools/presto_reference.py OUT.tsv [--root DIR] FILE [FILE ...]

One line a fact, four columns separated by tabs: what kind of fact, the file,
where in it, and the value. A file is named by its path under `--root` when
that is given, and by its own name when it is not. `crates/core/tests/presto_real.rs`
reads each fact through a template and has to say the same.

The readers are written with numpy and `struct` from PRESTO's C source
(https://github.com/scottransom/presto): `read_prepfoldinfo` in
src/prepfold_utils.c, `read_mask` in src/mask.c, `read_statsfile` in
src/rfifind.c and `read_inf_line_valstr` in src/ioinf.c. PRESTO itself is not
run. Which reader a file gets is told from its name:

- `.pfd`, folded profiles.
    - `field`, at `name`: a header field, a string or a number. A field of a
      structure is `topo.p1`.
    - `count`, at `name`: how many values the list has.
    - `value`, at `name,index`: one value of `dms`, `periods` or `pdots`.
    - `bin`, at `part,subband,bin`: one bin of a profile.
    - `profile`, at `part,subband`: the sum of a profile's bins.
    - `stat`, at `part,subband,name`: one field of a profile's statistics.
    - `shape`, at `profiles`: columns and column groups of the table.
    - `bestprof`, at the label: a value from the text file prepfold writes
      beside the `.pfd`, as printed there. This is PRESTO's own answer and not
      this script's. Only what follows from the `.pfd` alone is taken: the
      fields it repeats, `Data Folded`, and for a file of one subband the
      averages and deviations, which are sums over the parts.
- `.mask`, an rfifind mask.
    - `field`, at `name`.
    - `list`, at `name`: the numbers of a list, separated by commas.
    - `interval`, at `index`: how many channels are masked, and the channels
      the file lists.
- `.stats`, rfifind statistics.
    - `field`, at `name`.
    - `cell`, at `name,interval,channel`: one value.
    - `sum`, at `name`: the sum of the table's values.
- `.inf`, a text header.
    - `line`, at `index,label`: the value of a line.
    - `notes`, at `length`: how many bytes of notes there are.
- `.dat` and `.fft`, a time series and a transform.
    - `count`, at `samples` or `bins`.
    - `sample`, at `index`: one sample.
    - `complex`, at `index`: a bin's two numbers, separated by a comma. Bin 0
      is the zero frequency and the Nyquist frequency.
    - `dc`, at the `.dat` file: the sum of the samples of the time series
      beside a `.fft`, which its first number has to be.
"""

import argparse
import math
import os
import struct
import sys

import numpy as np

sys.dont_write_bytecode = True

INTS = "numdms numperiods numpdots nsub npart proflen numchan pstep pdstep dmstep ndmfact npfact".split()
STRINGS = "filenm candnm telescope pgdev".split()
DOUBLES = "dt startT endT tepoch bepoch avgvoverc lofreq chan_wid bestdm".split()
ORBIT = "p e x w t pd wd".split()
STATS = "numdata data_avg data_var numprof prof_avg prof_var redchi".split()


def spread(n, most):
    """`most` places spread over 0..n, the first and the last among them."""
    return range(n) if n <= most else sorted({round(i * (n - 1) / (most - 1)) for i in range(most)})


def pfd(path, name, out):
    with open(path, "rb") as f:
        raw = f.read()
    # The C reader swaps when npart does not come out between 1 and 10000.
    order = "<" if 1 <= struct.unpack_from("<i", raw, 16)[0] <= 10000 else ">"
    at = 0

    def take(form):
        nonlocal at
        values = struct.unpack_from(order + form, raw, at)
        at += struct.calcsize(order + form)
        return values

    head = dict(zip(INTS, take("12i")))
    for key, value in head.items():
        out("field", name, key, value)
    for key in STRINGS:
        (length,) = take("i")
        out("field", name, key, take(f"{length}s")[0].decode("latin-1"))
    for key in ("rastr", "decstr"):
        out("field", name, key, take("16s")[0].split(b"\0")[0].decode("latin-1"))
    for key, value in zip(DOUBLES, take("9d")):
        out("field", name, key, repr(value))
    for key in ("topo", "bary", "fold"):
        power, _, p1, p2, p3 = take("f4s3d")
        for field, value in (("pow", power), ("p1", p1), ("p2", p2), ("p3", p3)):
            out("field", name, f"{key}.{field}", repr(value))
    for key, value in zip(ORBIT, take("7d")):
        out("field", name, f"orb.{key}", repr(value))
    for key, count in (("dms", "numdms"), ("periods", "numperiods"), ("pdots", "numpdots")):
        values = take(f"{head[count]}d")
        out("count", name, key, len(values))
        for i in spread(len(values), 9):
            out("value", name, f"{key},{i}", repr(values[i]))
    shape = (head["npart"], head["nsub"], head["proflen"])
    profiles = np.array(take(f"{math.prod(shape)}d")).reshape(shape)
    stats = np.array(take(f"{7 * shape[0] * shape[1]}d")).reshape(shape[0], shape[1], 7)
    assert at == len(raw), f"{path}: read {at} of {len(raw)} bytes"
    out("shape", name, "profiles", f"{shape[1] * shape[2]},{shape[1]}")
    for i in spread(profiles.size, 100):
        part, sub, b = (int(v) for v in np.unravel_index(i, shape))
        out("bin", name, f"{part},{sub},{b}", repr(float(profiles[part, sub, b])))
    for i in spread(shape[0] * shape[1], 12):
        part, sub = divmod(i, shape[1])
        out("profile", name, f"{part},{sub}", repr(math.fsum(profiles[part, sub])))
        for k, key in enumerate(STATS):
            out("stat", name, f"{part},{sub},{key}", repr(float(stats[part, sub, k])))
    if os.path.exists(path + ".bestprof"):
        bestprof(path + ".bestprof", name, shape[1], out)


def bestprof(path, name, nsub, out):
    """The lines of a `.bestprof` that follow from the `.pfd` alone. The errors
    after `+/-` are worked out when the plot is made and are left out."""
    wanted = {"Input file", "Candidate", "Telescope", "Epoch_topo", "Epoch_bary (MJD)", "Epoch_bary", "T_sample", "Data Folded", "Profile Bins",
              "Best DM", "P_topo (ms)", "P'_topo (s/s)", "P''_topo (s/s^2)", "P_bary (ms)", "P'_bary (s/s)", "P''_bary (s/s^2)", "P_orb (s)"}
    if nsub == 1:
        wanted |= {"Data Avg", "Data StdDev", "Profile Avg", "Profile StdDev"}
    with open(path, encoding="latin-1") as f:
        for line in f:
            if line.startswith("# ") and "=" in line:
                label, value = (s.strip() for s in line[2:].split("=", 1))
                if label in wanted:
                    out("bestprof", name, label, value.split("+/-")[0].strip())


def mask(path, name, out):
    with open(path, "rb") as f:
        raw = f.read()
    for i, key in enumerate("timesigma freqsigma mjd dtint lofreq dfreq".split()):
        out("field", name, key, repr(struct.unpack_from("<d", raw, 8 * i)[0]))
    ints = np.frombuffer(raw, "<i4", offset=48)
    head = dict(zip("numchan numint ptsperint".split(), (int(v) for v in ints[:3])))
    at = 3
    for key in ("zap_chans", "zap_ints"):
        n = int(ints[at])
        head["num_" + key] = n
        out("list", name, key, ",".join(str(v) for v in ints[at + 1:at + 1 + n]))
        at += 1 + n
    for key, value in head.items():
        out("field", name, key, value)
    counts = ints[at:at + head["numint"]]
    at += head["numint"]
    for i, n in enumerate(int(c) for c in counts):
        # The reader takes a list only when some channels are masked and not all.
        listed = n if 0 < n < head["numchan"] else 0
        out("interval", name, i, ",".join(str(v) for v in [n, *ints[at:at + listed]]))
        at += listed
    assert at == len(ints), f"{path}: read {at} of {len(ints)} numbers"


def stats(path, name, out):
    with open(path, "rb") as f:
        raw = f.read()
    head = dict(zip("numchan numint ptsperint lobin numbetween".split(), struct.unpack_from("<5i", raw)))
    for key, value in head.items():
        out("field", name, key, value)
    shape = (3, head["numint"], head["numchan"])
    tables = np.frombuffer(raw, "<f4", offset=20)
    assert tables.size == math.prod(shape), path
    for key, table in zip(("datapow", "dataavg", "datastd"), tables.reshape(shape)):
        for i in spread(table.size, 40):
            interval, channel = divmod(i, shape[2])
            out("cell", name, f"{key},{interval},{channel}", repr(float(table[interval, channel])))
        out("sum", name, key, repr(math.fsum(table.ravel().tolist())))


def inf(path, name, out):
    with open(path, "rb") as f:
        lines = f.read().split(b"\n")
    for i, line in enumerate(lines):
        if line.startswith(b" Any additional notes"):
            out("notes", name, "length", len(b"\n".join(lines[i + 1:])))
            break
        # Character 40, or the last equals sign, as read_inf_line_valstr does.
        at = 40 if line[40:41] == b"=" else line.rindex(b"=")
        out("line", name, f"{i},{line[:at].decode().strip()}", line[at + 1:].decode().strip())


def dat(path, name, out):
    values = np.fromfile(path, "<f4")
    out("count", name, "samples", values.size)
    for i in spread(values.size, 60):
        out("sample", name, i, repr(float(values[i])))


def fft(path, name, out):
    values = np.fromfile(path, "<c8")
    out("count", name, "bins", values.size)
    for i in spread(values.size, 60):
        out("complex", name, i, f"{float(values[i].real)!r},{float(values[i].imag)!r}")
    series = os.path.splitext(path)[0] + ".dat"
    if os.path.exists(series):
        out("dc", name, os.path.basename(series), repr(math.fsum(np.fromfile(series, "<f4").tolist())))


READERS = {".pfd": pfd, ".mask": mask, ".stats": stats, ".inf": inf, ".dat": dat, ".fft": fft}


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
