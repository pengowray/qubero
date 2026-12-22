"""Write what h5py makes of HDF5 datasets whose values are in external files,
for the `hdf5` and `hdf5zip` templates to be checked against.

    python3 tools/hdf5_external_reference.py OUT.tsv --root DIR FILE [FILE ...]

Needs h5py and numpy. One line a fact, four columns separated by tabs: what
kind of fact, the HDF5 file by its path under `--root`, where in it, and the
value. `crates/core/tests/hdf5_external_real.rs` reads each fact through a
template and has to say the same.

From h5py, for each dataset with external storage:

- `shape`, at `dataset`: its dimensions, separated by commas.
- `type`, at `dataset`: its element type and byte order as numpy writes them,
  `>f4` or `<i2`.
- `slot`, at `dataset,slot`: the file's name, the offset in it and the size,
  separated by commas.
- `value`, at `dataset,row,column`: one value, as the number its type holds.
- `sum`, at `dataset,row`: the values of one row added up in 64 bits, a float
  as a double, in the order they are stored.

Rows are only written when the external files have all of them. h5py reads
zeros for the rest, so which rows those are is worked out here:

- `there`, at `dataset`: how many whole rows the files have, how many bytes
  they have after the last whole row, and how many bytes of the dataset are
  missing, separated by commas. Each slot has the bytes of its file from the
  slot's offset, as many as its size at most, and the count stops at the first
  slot whose file ends early. The rows are also read straight from the files
  with numpy that way, and have to equal what h5py reads.

h5py has no call for the message itself, so it is found in the file's bytes:

- `message`, at `dataset`: where the body of the external data files message
  is, its version, how many slots are allocated and used, and the address of
  the local heap, separated by commas. It is the one place in the file with a
  version of 1, three zero bytes, the number of slots h5py gives, and an
  address where `HEAP` is and whose data segment has the files' names.
"""

import argparse
import os
import struct

import h5py
import numpy as np


def spread(n, most):
    """At most `most` indices of `n`, the first and the last among them."""
    return sorted({int(i) for i in np.linspace(0, n - 1, min(n, most))}) if n else []


def message(raw, slots):
    """The external data files message whose slots are `slots`, in `raw`."""
    found = []
    at = -1
    while (at := raw.find(b"\1\0\0\0", at + 1)) >= 0:
        body = raw[at:at + 16 + 24 * len(slots)]
        if len(body) < 16 + 24 * len(slots):
            break
        allocated, used, heap = struct.unpack_from("<HHQ", body, 4)
        if used != len(slots) or allocated < used or raw[heap:heap + 4] != b"HEAP":
            continue
        segment = struct.unpack_from("<Q", raw, heap + 24)[0]
        read = []
        for i in range(used):
            name, offset, size = struct.unpack_from("<QQQ", body, 16 + 24 * i)
            text = raw[segment + name:raw.index(b"\0", segment + name)]
            read.append((text.decode(), offset, size))
        if read == slots:
            found.append((at, 1, allocated, used, heap))
    assert len(found) == 1, found
    return found[0]


def dataset(d, raw, name, out):
    where = d.name
    slots = [(n, int(o), int(s)) for n, o, s in d.external]
    out("shape", where, ",".join(map(str, d.shape)))
    out("type", where, d.dtype.str)
    out("message", where, ",".join(map(str, message(raw, slots))))
    for i, slot in enumerate(slots):
        out("slot", f"{where},{i}", ",".join(map(str, slot)))
    size = d.size * d.dtype.itemsize
    row = size // d.shape[0]
    there, left = b"", size
    for file, offset, reserved in slots:
        take = min(reserved, left)
        with open(file, "rb") as f:
            f.seek(offset)
            part = f.read(take)
        there += part
        left -= take
        if len(part) < take or left == 0:
            break
    rows = len(there) // row
    out("there", where, f"{rows},{len(there) - rows * row},{size - len(there)}")
    values = d[:rows].reshape(rows, -1)
    direct = np.frombuffer(there[:rows * row], d.dtype).reshape(rows, -1)
    assert values.tobytes() == direct.tobytes(), f"{name}: h5py and the files differ"
    of = (lambda v: repr(float(v))) if d.dtype.kind == "f" else (lambda v: str(int(v)))
    for r in range(rows):
        for c in spread(values.shape[1], 25):
            out("value", f"{where},{r},{c}", of(values[r, c]))
        # One addition after another, since numpy adds in pairs and the last
        # digits differ.
        total = 0.0 if d.dtype.kind == "f" else 0
        for v in values[r]:
            total += v.item()
        out("sum", f"{where},{r}", of(total))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("out")
    ap.add_argument("--root", required=True)
    ap.add_argument("files", nargs="+")
    args = ap.parse_args()
    lines = ["# kind\tfile\twhere\tvalue"]
    back = os.getcwd()
    out_path = os.path.abspath(args.out)
    root = os.path.abspath(args.root)
    for path in [os.path.abspath(p) for p in args.files]:
        name = os.path.relpath(path, root).replace(os.sep, "/")
        # HDF5 opens a relative external file name from the working directory.
        os.chdir(os.path.dirname(path))
        raw = open(path, "rb").read()
        before = len(lines)

        def out(kind, where, value):
            lines.append(f"{kind}\t{name}\t{where}\t{value}")

        with h5py.File(path, "r") as f:
            def visit(_, item):
                if isinstance(item, h5py.Dataset) and item.external:
                    dataset(item, raw, name, out)
            f.visititems(visit)
        os.chdir(back)
        print(f"{name}: {len(lines) - before} facts")
    with open(out_path, "w", newline="\n") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
