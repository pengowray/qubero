"""Which order the samples of MeerKAT's PSRDADA files are in, told from the
samples themselves.

    python3 -I tools/dada_sample_order.py COLLECTION/dada

`sample_mkbf.dada` (NPOL 2, NCHAN 1024): the mean power of each run of 256
complex samples. If a run is one channel and the runs go channel by channel
inside a polarisation, the power follows the band for 1,024 runs, drops at the
band's edge and starts again. If polarisations alternated run by run, even and
odd runs would differ and nothing would happen at run 1,024.

`sample_meerkat.dada` (NPOL 2, NCHAN 1): whether polarisations alternate byte
by byte or come in blocks of HEAP_NBYTES (4,096). Alternating, even and odd
bytes are two streams: they differ in spread, and a byte is correlated with the
one two places on and not with its neighbour.
"""

import sys

import numpy as np

folder = sys.argv[1]

raw = np.fromfile(f"{folder}/sample_mkbf.dada", np.int8, offset=4096).astype(np.float32)
power = (np.abs(raw.view(np.complex64).reshape(-1, 256)) ** 2).mean(axis=1)
print("sample_mkbf.dada, mean power by run of 256 samples")
for at in (0, 512, 1016, 1024, 1536, 2040):
    print(f"  runs {at} to {at + 7}:", *power[at:at + 8].round(1))
print("  even runs over odd runs:", round(float(power[::2].mean() / power[1::2].mean()), 3))
print("  first 1,024 over the rest:", round(float(power[:1024].mean() / power[1024:].mean()), 3))

x = np.fromfile(f"{folder}/sample_meerkat.dada", np.int8, offset=4096).astype(float)
print("sample_meerkat.dada")
print("  spread of even and odd bytes:", x[::2].std().round(2), x[1::2].std().round(2))
print("  spread of each 4,096 bytes:", *x[: x.size // 4096 * 4096].reshape(-1, 4096).std(axis=1).round(2))
c = x - x.mean()
print("  correlation 1 to 4 bytes on:", *(round(float((c[:-k] * c[k:]).mean() / c.var()), 3) for k in range(1, 5)))
