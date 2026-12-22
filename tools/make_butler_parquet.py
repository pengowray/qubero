"""Write Parquet catalogs the way the Rubin Observatory's data Butler writes
them, for Qubero to be checked against.

    python -I tools/make_butler_parquet.py DP1.yaml OUT_DIR
    python -I tools/make_butler_parquet.py arrays OUT_DIR

DP1.yaml is `python/lsst/sdm/schemas/dp1.yaml` from `lsst/sdm_schemas`, the
Felis description of Data Preview 1's tables. Every column of a table is
written with its name, type, unit and description from there. The values are
made up from a fixed seed, in plausible ranges, so the files are the same on
every run with the same libraries.

The writing is Rubin's own code from `lsst-daf-butler`: `ParquetFormatter`
turns an astropy table with `astropy_to_arrow` and a pandas frame with
`pandas_to_arrow`, then calls `pq.write_table` with the row group size from
`compute_row_group_size`. This script calls the same four functions.

- `dp1_DiaSource.parquet`: every DiaSource column, from an astropy table.
  The units and descriptions are in the Arrow field metadata and in
  `table_meta_yaml`; text columns have `lsst::arrow::len::<column>`.
- `dp1_Visit.parquet`: every Visit column, from a pandas frame indexed by
  `visit`, so the file has pandas metadata as well.

The second command needs no schema and writes `butler_arrays.parquet`, whose
columns hold an array in each row, from an astropy table. The columns are made
up, since no DP1 table has one. `astropy_to_arrow` writes such a column as a
list of a fixed size, and gives the array's dimensions under
`lsst::arrow::shape::<column>` only where there are two or more. It drops an
astropy mask on an array column, so the file has no nulls.
"""

import os
import sys

import numpy as np
import pandas as pd
import pyarrow.parquet as pq
import yaml
from astropy.table import Column, MaskedColumn, Table
from lsst.daf.butler.formatters.parquet import (
    astropy_to_arrow,
    compute_row_group_size,
    pandas_to_arrow,
)

ROWS = {"DiaSource": 40, "Visit": 12}
BANDS = np.array(list("ugrizy"))
# The DP1 field around the Extended Chandra Deep Field South, and the
# nights of late 2024 it was observed on.
RA, DEC, MJD = 53.13, -28.10, 60623.0


def table(schema, name):
    return next(t for t in schema["tables"] if t["name"] == name)


def values(col, n, rng):
    """Made-up values for one column, by its type and what its name says."""
    kind, name = col["datatype"], col["name"]
    if kind == "boolean":
        return rng.random(n) < 0.05
    if kind in ("char", "string", "unicode", "text"):
        width = int(col.get("length", 8))
        if name == "band" or width == 1:
            return BANDS[rng.integers(0, 6, n)]
        if name == "physical_filter":
            return np.array([f"{b}_{rng.integers(1, 7):02d}" for b in BANDS[rng.integers(0, 6, n)]])
        return np.array([f"{name}{i}"[:width] for i in range(n)])
    if kind == "timestamp":
        start = np.datetime64("2024-11-09T01:00:00", "ns")
        return start + (np.sort(rng.random(n)) * 30 * 86400e9).astype("timedelta64[ns]")
    if kind in ("long", "int", "short", "byte"):
        if name.endswith("Id") or name in ("visit", "detector"):
            base = {"visit": 2024110800000, "detector": 0}.get(name, 611255141361123345)
            step = 1 if name in ("visit", "detector") else 1 << 12
            ids = base + step * np.arange(n, dtype=np.int64)
            return ids if name != "detector" else rng.integers(0, 9, n)
        dtype = {"long": np.int64, "int": np.int32, "short": np.int16, "byte": np.int8}[kind]
        return rng.integers(0, 100, n).astype(dtype)
    dtype = np.float64 if kind == "double" else np.float32
    unit = col.get("ivoa:unit") or ""
    if name in ("ra", "coord_ra") or name.endswith("_ra"):
        v = RA + rng.normal(0, 0.3, n)
    elif name in ("dec", "coord_dec") or name.endswith("_dec"):
        v = DEC + rng.normal(0, 0.3, n)
    elif unit == "d" or name.lower().endswith("mjd") or "Mjd" in name:
        v = MJD + np.sort(rng.random(n)) * 30
    elif unit == "deg":
        v = rng.uniform(0, 90, n)
    elif unit == "pixel" or name in ("x", "y"):
        v = rng.uniform(0, 4000, n)
    elif "Err" in name or "Sigma" in name:
        v = np.abs(rng.normal(50, 15, n))
    elif unit.startswith("nJy"):
        v = rng.lognormal(7, 1.2, n)
    else:
        v = rng.normal(1, 0.5, n)
    return v.astype(dtype)


def columns(schema, name, rng):
    t = table(schema, name)
    n = ROWS[name]
    for col in t["columns"]:
        yield col, values(col, n, rng)


def diasource(schema, rng):
    t = Table()
    for col, v in columns(schema, "DiaSource", rng):
        kw = {"description": col.get("description", "").strip()}
        if col.get("ivoa:unit"):
            kw["unit"] = col["ivoa:unit"]
        if v.dtype.kind == "f" and col.get("nullable", True):
            # A few missing measurements, as real catalogs have.
            mask = rng.random(len(v)) < 0.1
            t[col["name"]] = MaskedColumn(v, mask=mask, **kw)
        else:
            t[col["name"]] = Column(v, **kw)
    t.meta["dp1_table"] = "DiaSource"
    return astropy_to_arrow(t)


def visit(schema, rng):
    data = {col["name"]: v for col, v in columns(schema, "Visit", rng)}
    frame = pd.DataFrame(data).set_index("visit")
    return pandas_to_arrow(frame)


def arrays(rng):
    n = 40
    t = Table()
    t["object_id"] = Column(611255141361123345 + 4096 * np.arange(n, dtype=np.int64), description="Identifier of the object.")
    flux = rng.lognormal(7, 1.2, (n, 1)) * np.array([0.42, 0.71, 0.88, 0.95, 1.0])
    t["ap_flux"] = Column(flux.astype("f4"), unit="nJy", description="Flux in each of 5 apertures, smallest first.")
    side = rng.normal(0, 0.05, (n, 3, 3))
    t["shape_cov"] = Column(np.round(side @ side.transpose(0, 2, 1), 6), unit="arcsec4", description="Covariance of the second moments ixx, iyy and ixy.")
    t["trace"] = Column(np.arange(n * 12, dtype=np.int16).reshape(n, 2, 3, 2), unit="adu", description="Counts by amplifier, row and column.")
    t["used"] = Column(rng.random((n, 3)) < 0.8, description="Whether each of 3 visits was used.")
    return astropy_to_arrow(t)


def write(arrow, path):
    pq.write_table(arrow, path, row_group_size=compute_row_group_size(arrow.schema))
    print(f"{os.path.basename(path)}: {arrow.num_rows} rows, {arrow.num_columns} columns")


def main():
    if sys.argv[1] == "arrays":
        return write(arrays(np.random.default_rng(20261223)), os.path.join(sys.argv[2], "butler_arrays.parquet"))
    with open(sys.argv[1], encoding="utf-8") as fd:
        schema = yaml.safe_load(fd)
    out = sys.argv[2]
    rng = np.random.default_rng(20241209)
    write(diasource(schema, rng), os.path.join(out, "dp1_DiaSource.parquet"))
    write(visit(schema, rng), os.path.join(out, "dp1_Visit.parquet"))


if __name__ == "__main__":
    main()
