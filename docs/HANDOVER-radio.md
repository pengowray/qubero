# Handover: radio telescope files

Written 2026-11-25, and brought up to date after the SIGPROC and GUPPI work
the same day. Which radio telescope formats Qubero reads, how that was
checked, and what is left, in the order it was asked for: PSRFITS search
mode (1-bit and 2-bit), Breakthrough Listen filterbank files in HDF5, SIGPROC
filterbank, GUPPI raw voltages, LOFAR beamformed HDF5. VDIF and PSRDADA were
added on 2026-12-11, and LOFAR's pair of files and PRESTO on 2026-12-22; see
their sections below.

## Done

| What | Commit |
|---|---|
| A `TFORMn` repeat count of six or more digits (`393216X`, `458752B`) read as five digits and a type letter of `6`, so the `DATA` column of every PSRFITS search-mode file covered no bytes and 96% of the file was a gap in its rows. | dfa34552 |
| The `DATA` cell of a PSRFITS `SUBINT` table reads as a run of `NBITS`-wide samples (1, 2, 4 or 8) when `NBITS * NCHAN * NPOL * NSBLK` is exactly the bits its `TFORMn` counts, first channel in the top bits of a byte. The run is a table, one row per time sample and one column per channel, at `1/TBIN` rows a second, with `NBITS`, `NCHAN`, `NPOL`, `NSBLK`, `TBIN` and `CHAN_BW` as its facts. Any other `DATA` column (fold mode, or cards that do not add up) keeps its `TFORMn` reading. | 70c46e1c |
| `fits_contents` reads `FITSTYPE` and `OBS_MODE` from the primary header, and the toolbar names the file "PSRFITS search mode (filterbank samples) · FITS", or fold mode, or calibration. | 70c46e1c, 3ec159f3 |
| `NBITS`, `NCHAN`, `NPOL` and `NSBLK` read as numbers unless a quote or `*` comes before the comment, so a header that quotes an unused one still reads. | c7c694d5 |
| HDF5 filter 32008 (bitshuffle, with or without its LZ4 blocks) is undone in the chunk panel, as one step: "bitshuffle with lz4", or "bitshuffle" when the blocks are not compressed. It was two steps, the first called "bitshuffle LZ4", until 6ff6e25a. | cb9beb61, 6ff6e25a |
| The chunk panel found an HDF5 dataset's datatype only among the messages before the layout message. The Breakthrough Listen files keep it two continuation blocks down, so their chunks unpacked with no element type and no values shown. | 525c7692 |
| `radio_real` checks all of this against astropy and h5py (see below). | c25d2a70 |
| A table fact carries a label and a unit (`TableFact`, `FactUnit` in `template.rs`). The PSRFITS sample table shows `TBIN 0.000125 s` and `CHAN_BW -3 MHz`, by keyword, with the unit read from the `[...]` at the front of the card's comment; WAV, AIFF and AU sample rates are in Hz. The report shows the same. | 6ff6e25a |
| A table's rate is a real. `1/TBIN` for GBT's 40.96 us is 24,414.0625 rows a second, and a filterbank sampled every 15 s has a rate below one. | 6ff6e25a |
| SIGPROC filterbank (`sigproc.rs`) and GUPPI raw voltages (`guppi.rs`), each sniffed, each a table with facts, and both checked against numpy readers (see below). Toolbar: "SIGPROC filterbank file", "GUPPI raw voltages". | 99b18b1a, e42f4dd6 |
| A table wider than 4,096 columns arrives turned, with `rows` greyed out ("Too many channels to show samples as rows. The limit is 4,096 channels."). The 0002 `.fil` (180,224 columns) threw a RangeError from a spread of every column head. The chunk panel's filter rows are stacked, name above sizes, since `bitshuffle with lz4` and `fletcher32` ran under the sizes. A rate that is not whole says `0.0002926 s apart` rather than `1/3,417.969 s apart`. | f3d35f18 |
| The 200 MB GJ699 `.gpuspec.0002.h5` kept the page busy for minutes after it opened, and going to `2504` took a minute before the offset could even be typed. The listing opened the whole chunk index: 3,500 entries, under the 50,000-item limit, but each in a different 64 KiB chunk of the file, against a cache of 512. Every chunk that landed set off a walk of the listing that dropped another chunk it needed. A structure now arrives closed once the walk has read nodes from 128 chunks (`CHUNK_BUDGET` in `flatten.ts`). In headless Chromium: before, the page did not settle in 300 s; after, the row at `0x2500` is drawn 155 ms after Enter and the page answers again within 1 s, for `0xb001f87` (chunk 3,277) too, and for the 1.17 GB GJ388 file. | see git log |
| Every length of time goes through `web/src/timetext.ts`, which picks ns, µs, ms or s from the value: `TBIN 341.3 ns`, `341.3 ns apart`, `TBIN 64 µs` (the card's `6.4E-05 s` on hover). A whole rate is a time too: `125 µs apart`, not `1/8,000 s apart`. From a minute up, `4 min 12 s`. It replaced the table bar's spacing, the report's `secondsText`, the value plot's axis and hover, the WAV outline's `4:12` and the APNG frame delay. A table's time column takes the unit its last row calls for: `time (ms)` for a PSRFITS row of 64 µs samples. | see git log |
| Columns come in groups: SIGPROC `nifs` and PSRFITS `NPOL` (`ColumnGroups` in `template.rs`). With more than one, a column is `IF 1 channel 4` or `pol 1 channel 4`, and its hover is `Intermediate frequency (IF) [1] (of 2), channel [4] (of 64)`. GUPPI raw headers stay `pol 0 real`, with `Polarisation [0] (of 2), real part` on hover (`TableShape::titles`), and the bar says `NPOL 4 (2 pols, each real and imaginary)` so the 4 and the 2 agree (`TableFact::noted_when`). Every column is numbered from 0, like the table's title; until 2026-11-26 they counted from 1 (`IF 2 channel 5`, `pol 1 real`). | see git log |
| A table inside lists the template names says which one it is, by index from 0 as the inspector writes it: `samples, blocks[1] (of 128), channels[2] (of 64)` for GUPPI, `samples, hdus[3] (of 4), rows[5] (of 2,224)` for the PSRFITS `bpsr111206_072835_beam10.sf`, in the bar, the tab (`blocks[1], channels[2]`), the hover and the export's file name (`samples.blocks[1].channels[2]`; `web/src/tableplace.ts`). Until 2026-11-26 these counted from 1 (`block 2 of 128`, `samples.block2.channel3`). GUPPI channels and FITS rows were counted as items, since the word was lost on the size window around each one. | see git log |
| PSRFITS 8-bit search data with four polarisation products (Parkes UWL, Medusa backend; see "8-bit, four polarisations" below). The sample table names its column groups from `POL_TYPE` when it is one of four known values (`AA+BB`, `AABB`, `AABBCRCI`, `IQUV`; the header template gives them as examples, not as a closed list) and names as many products as `NPOL`: `CR channel 4`, with `Polarisation product CR [2] (of 4), channel [4] (of 3,328)` on hover. Any other `POL_TYPE`, or none, keeps `pol 2 channel 4`. `POL_TYPE`, `ZERO_OFF` and `SIGNINT` are among the table's facts when the header has them. With `SIGNINT = 1`, 8-bit samples read as signed (`i8`); with 0 or absent, unsigned (`u8`); a quoted `'1'` or `'0'` reads as the bare number does; `SIGNINT` is among the cards read as a number unless quoted (`PSRFITS_NUMERIC` in `fits_cards.rs`). A fact whose card holds a quoted string shows its text (`TableFact::or_text`): `POL_TYPE AABBCRCI`, and the `SIGNINT 0` the Parkes 1-bit files write as `'0'`. Nothing is scaled: the samples are shown as stored. `ColumnGroups::named_by` and `GroupNames` in `template.rs`; `names` on `ColumnGroupsInfo` and its DTO. | see git log |
| The toolbar's file type is written shorter rather than cut (`web/src/labelfit.ts`): up to its middle dot, then without a bracketed remark at its end, then up to its first comma, then the template's own name. `PSRFITS search mode`, `HDF5`. The shortest form sets the label's minimum width. | see git log |
| VDIF (`vdif.rs`): frames of a 32-byte header (16 with the legacy bit), each header word one row, words 4 to 7 read by EDV (1 NICT, 2 ALMA, 3 VLBA, 4 multiplexed), the reference epoch as a date, the frame's second as a UTC time with leap seconds counted, and the data array as a table of offset binary codes. Sniffed by the `.vdif` extension when the header makes sense and the next frame's header agrees. Toolbar: "VDIF voltage frames". See "VDIF" below. | 11354014, dd79daac, 06510978 |
| VDIF and PSRDADA checked against numpy and astropy (`radio_reference.py`) and against the values baseband's tests assert (`radio_real.rs`). See "VDIF and PSRDADA" below. | 20e4f1ad, cc555d67 |
| Each VDIF header word's row reads as its fields (reworded on 2026-12-22, see "VDIF and PSRDADA" below); `frame_bytes` lost its `By` unit in the table bar; grouped columns past 1,024 complex channels are tested. | 712a0c9e, 079076e4 |
| PSRDADA (`dada.rs`): the header as lines of key, value and the rest of the line, NUL padding to `HDR_SIZE`, then 8-bit one-channel samples as a table at `1e6 / TSAMP` rows a second; any other data stays bytes. Sniffed by `HEADER` with `HDR_SIZE`, or `HDR_SIZE` with `HDR_VERSION`, and by name for `.dada`, `.sub` and `.hdr` with `HDR_SIZE` alone. Toolbar: "PSRDADA file" (the label is "PSRDADA" and the toolbar adds "file"), or "PSRDADA header" when nothing follows the header. "PSRDADA file" and "VDIF voltage frames" were seen in the browser; "PSRDADA header" was not. See "PSRDADA" below. | 11354014, 361c21ed, 06510978 |
| A table fact, or any other connection, written as a path into an earlier field (`Expr::Within`, `within(&["header", "thread_id"])`) found no field, so the fact was dropped without a word. `origin.rs` follows the path now. This reaches every template that sizes or counts through `within`: those connections now name the field. | de53c4ab |
| A part of a record's one-line reading can show the value of another field, one that works out what the stored field means (`Ty::line_shows`, `LinePart::shows`; `shown as` in the template's text form). The part still selects the stored field's bits, and its tooltip has the stored value. VDIF's rows use it: `frame length 5,032 bytes · 1 channel · version 1`. | added 2026-12-22 |
| MeerKAT MKBF heaps in PSRDADA files read as samples: heap, polarisation, channel, then a table of 256 complex samples. See "PSRDADA" below. | added 2026-12-22 |
| An HDF5 dataset with external storage (message 0x07) names its external files where its values would be, and in the Contents list (`hdf5_external.rs`). A folder that has the `.h5` and its external files opens as one dataset with its values as a table (`hdf5_folder.rs`, template `hdf5zip`). LOFAR's `_bf.h5` and `_bf.raw` are read this way. See "LOFAR beamformed HDF5" below. | eeb62dea, c78e2732, 94cc94f1, 858d733a |
| PRESTO's `.pfd`, `.mask`, `.stats`, `.inf`, `.dat` and `.fft` (`crates/core/src/formats/presto/`). See "PRESTO" below. | 7ec754ee, 5c6eca98 |
| A table's time column has one decimal place when the step is less than ten of its unit and not a whole number of them: MKBF's 1.88 µs steps read `1.9`, `3.8`, not `2`, `4`. | ef1b6e1c |
| `spans_probe` and `cover_probe` pick a template by the file's name too (`sniff_named`), as the app does, so VDIF, TGA and the rest of `BY_EXTENSION` are probed. | 9987288f |

### Bit order inside a byte

The PSRFITS definition was not read for this: its page is on
www.atnf.csiro.au, which was not among the hosts this work could fetch from.
What was checked instead is the data. `tools/psrfits_bit_order.py` unpacks
the first 20 rows both ways and compares the correlation of neighbouring
channels inside a byte with the correlation across a byte boundary, which
only agree in the order the samples were packed. Top bits first: 0.1287 and
0.1544 for the Parkes 1-bit file, 0.0829 and 0.0827 for the HTRU 2-bit file.
Low bits first gives 0.0096 and 0.0002 across the boundary. astropy's own
bit-column unpacking (`_unwrapx`) is top bit first too, which is the FITS
standard's order for an `X` column.

### What Qubero did with each real file, before and after

`cover_probe` and `spans_probe`, bytes of the file the annotation spans name:

| File | Before | After |
|---|---|---|
| `PH0037_01711.sf`, Parkes 1-bit, 26.5 MB | 1,069,824 (4.0%) | 26,530,560 (100%) |
| `bpsr111206_072835_beam10.sf`, HTRU 2-bit, 1.06 GB | 40,125,632 (3.8%) | 1,060,390,080 (100%) |
| GJ699 `.gpuspec.0002.h5`, float32, 200 MB | 199,692,678 (99.99%) | the same; chunks now unpack, with values |
| GJ388 `.gpuspec.8.0001.h5`, uint8, 1.17 GB | 1,169,093,978 (99.999%) | the same; chunks now unpack, with values |
| `guppi_58326_..._0001.0002.fil`, BL Parkes, 32-bit, 2.2 MB | 0 (no template) | 2,163,083 (100%) |
| `guppi_58275_..._0001.0001.stokesI.8b.fil`, BL Parkes, 8-bit, 7.2 MB | 0 (no template) | 7,209,305 (100%) |
| `guppi_58275_..._0001.0000.fil`, BL Parkes, header only, 395 bytes | 0 (no template) | 395 (100%) |
| `blc2_2bit_guppi_57396_VOYAGER1_0002.0013.raw`, BL GBT, 2-bit, 66 MB | 0 (no template) | 66,138,624 (100%) |
| `uwl_190429_134742_11-1row.sf`, Parkes UWL (Medusa), 8-bit, 4 polarisation products, first row of a 12.3 GB file, 54.8 MB | 54,820,800 (100%), columns `pol 0 channel 0` to `pol 3 channel 3327` | 54,820,800 (100%) in 19 spans; columns `AA channel 0` to `CI channel 3327` |

`cover_probe`'s own tree walk stops after 3,000,000 nodes, and one row of
1-bit samples is 393,216 of them, so its tree column (413,374 bytes after)
measures that limit, not the template. `check_tree` reads all four files with
no errors, before and after.

`spans_probe` over the whole 1-bit file after the change: 10,368 spans, no
gaps, and the spans add up to the file's 26,530,560 bytes. The bytes after
the last row (424 in the 1-bit file, 192 in the 2-bit file) are all zero and
are the padding to a 2880-byte block that every FITS data unit has. None of
the 13 Parkes files of that pointing, nor the HTRU file, has a part row
after its `NAXIS2` rows: in each, the bytes after the rows are exactly that
padding.

### How it was checked

`tools/radio_reference.py` writes one fact a line from astropy, h5py and
hdf5plugin; `crates/core/tests/radio_real.rs` reads each fact through the
template and fails on any difference.

- The sample collection: `psrfits/parkes-1bit-2rows.sf` and
  `psrfits/htru-2bit-1row.sf`, cut from the two observations (CC BY 4.0,
  CSIRO), and `hdf5/filterbank-bitshuffle.h5`, made from seeded random
  numbers. `tools/make_radio_samples.py` in the collection writes all three.
  552 facts in `crates/core/tests/fixtures/radio/reference.tsv`.
- Whole files, in `qubero2-extras/radio` (links to the copies in
  space-eels' `data/`, with `sources.tsv`): 4,170 facts in
  `radio_reference.tsv`. For each PSRFITS file: 17 card values, the row
  count, 96 float cells, 1,920 single samples spread over 12 rows and 36
  sums of runs of samples. For each HDF5 file: 14 chunks, each with its
  offset, stored size, unpacked size, the FNV-1a hash of all its unpacked
  bytes and its first four elements as the chunk panel shows them.

The 2-bit reference unpacks top bits first with numpy shifts, so it agrees
with the template by construction on bit order; the correlation check above
is what tests the order.

SIGPROC and GUPPI, added later, are checked the same way. No third party
reader was used: blimpy, your and sigpyproc are not installed, and PyPI was
not among the hosts that work could download from. `radio_reference.py`
reads both from the published layouts with numpy, written apart from the
templates. For one filterbank there is also a second reference: the HDF5
copy Breakthrough Listen published of the header-only `0000.fil`, whose
attributes h5py reads. All of its 17 values agree, once `src_raj` and
`src_dej` are converted: the `.fil` holds them as `hhmmss.s` and
`ddmmss.s`, the HDF5 copy as hours and degrees.

- Whole files: 843 new facts (header records, where the samples start,
  values, sums, block placement, cards, 2-bit codes) in the four files
  above. With the earlier 4,170, 5,013 facts; none differ.
- Collection: `sigproc/synthetic-32bit-2if.fil` (a part time sample at the
  end), `guppi/synthetic-8bit-directio.raw` (DIRECTIO = 1, the second block
  cut 100 bytes short) and `guppi/synthetic-2bit.raw`, from seeded random
  numbers. 505 new facts; with the earlier 552, 1,057; none differ.

What was checked about the GUPPI layout against the Voyager 1 file, rather
than taken from memory: the samples are channel by channel (the share of
outer 2-bit levels changes smoothly within each 1/64 of a block and jumps
between them), and the first two values of each byte behave as one pair and
the last two as another. `NPKT * PKTSIZE = BLOCSIZE`, so a channel has
`BLOCSIZE * 8 / (OBSNCHAN * NPOL * NBITS)` time samples: `NPOL = 4` already
counts real and imaginary. The earlier version of this note had an extra
factor of 2.

### 8-bit, four polarisations (Parkes UWL)

Added 2026-12-10, for space-eels, which reads Parkes UWL search-mode files.
Every search-mode product the Parkes archive serves for the receivers
space-eels uses is PSRFITS `.sf`, so no new container format was needed;
what was missing was this one variant. The file is
`uwl_190429_134742_11.sf` (project P1018, CSIRO collection 39663,
https://doi.org/10.25919/5ccc698a95721, CC BY 4.0 by the collection's
metadata at `data.csiro.au/dap/ws/v2/collections/39663`): `NBITS 8`,
`NCHAN 3328`, `NPOL 4`, `POL_TYPE 'AABBCRCI'`, `NSBLK 4096`, `ZERO_OFF
127.5`, `SIGNINT 0`, `NSUBOFFS 2464`, `TDIM10 '(3328,4,4096)'`.

The template already read its `DATA` cell as a run of `u8` samples, 13,312
columns a time sample, in the right order. What changed is the column names
(`AA channel 0` ... `CI channel 3327` rather than `pol 0 channel 0` ... `pol
3 channel 3327`) and the facts above the table. The `u8` reading of an 8-bit
cell is the one the template had before; `radio_real` was first run after
the change, and no sample or sum differed from the reference.

What was checked about the order of the samples in a row (time slowest, then
polarisation, then channel):

- astropy's table reader, which shapes the cell by `TDIMn`, gives the same
  bytes shaped `(NSBLK, NPOL, NCHAN)`, which is how space-eels'
  `uwl_search.py` reads them. That compares the same bytes reshaped the same
  way, so it confirms where the cell is, not the order.
- What does test the order is in the data. Summed over all channels, the AA
  and BB totals of each time sample rise and fall together (correlation 0.69
  in the first row), while CR and CI behave differently (AA with CR -0.37,
  AA with CI 0.21). Taken in any other order, each "product" is a mix of all
  four and every pair correlates about alike (0.58, 0.57, 0.61 with the
  polarisation fastest). `radio_reference.py` stops if this does not hold.
- The radiometer equation, which `uwl_search.py`'s measured noise matched
  (0.0628 against 0.0625), does not test the order: the writer stores every
  product with the same spread of levels, so the wrong orders give 0.0629
  and 0.0606 against 0.0631 for the right one. It is printed, not tested.

`CR` and `CI` are stored as unsigned bytes centred on 127.5, like `AA` and
`BB` (byte mean 127.50, sd 15.94 for all four in a sample of channels). They
become signed only once `ZERO_OFF`, `DAT_SCL` and `DAT_OFFS` are applied,
which Qubero does not do. So `SIGNINT 0` and the `u8` reading are right for
this file.

- Collection: `psrfits/uwl-8bit-4pol-2rows.sf`, 665,280 bytes, the first 4
  time samples of the first two rows, cut by `make_radio_samples.py
  --uwl-8bit` with `NSBLK`, `NAXIS1`, `TFORM10` and `TDIM10` rewritten. 476
  facts.
- Whole files: `uwl_190429_134742_11-1row.sf`, the first row, a copy made by
  `tools/psrfits_first_rows.py` (the 12.3 GB file is not linked, since
  `radio_real` reads whole files into memory). 249 facts.
- Both: the cards, a `shape` fact (`13312,4,AA,BB,CR,CI`, which the test
  reads from `table_shape`, and the test checks every card the table shows
  as a fact against the reference's card), single samples of each product
  at channels 0, 1, 1664 and 3327 of the first, middle and last time sample,
  and the sum of each product's channels in the first and last time sample.
  The earlier PSRFITS files gained `ZERO_OFF`, `SIGNINT`, `NSUBOFFS` and
  `shape` facts (`96,1,AA+BB`); none of their earlier facts changed.
- Totals: 1,541 facts for the collection (1,057 before) and 5,270 for whole
  files (5,013 before); none differ. `radio_reference.py` needs astropy,
  numpy, h5py and hdf5plugin; the space-eels `.venv` interpreter has them.
- The `CR`/`CI` byte statistics and the four readers' rules (PRESTO, dspsr,
  sigpyproc, psrfits_utils) come from research notes written for this task,
  which read those readers' source; their source was not read here. The
  "Before" figure for this file in the table above is from the same notes'
  probe, not measured here.

### VDIF and PSRDADA (added 2026-12-11)

What each was read from:

- VDIF: the specification, release 1.1.1 (June 2014, vlbi.org), read in
  full, and the EDV descriptions on vlbi.org for EDV 1 (NICT), 2 (ALMA), 3
  (VLBA) and 4. The EDV `0xab` description (Mark 5B over VDIF) was fetched
  and not read; such words stay plain.
- PSRDADA: the header chapter of the DADA software specification
  (`header.tex` in the psrdada repository). It lists keys and nothing about
  the samples. The sample layout is baseband's DADA reader, read as text.
- baseband (GPL-3.0) was read as source text only; none of it was run.

Samples: baseband's six VDIF and three PSRDADA test files, in the
collection's `vdif/` and `dada/` (collection commit be69145):

| File | Bytes | What it is |
|---|---|---|
| `vdif/sample.vdif` | 80,512 | EDV 3, 16 frames of 5,032 bytes in 8 threads, 2-bit real, 1 channel |
| `vdif/sample_vlbi.vdif` | 80,512 | the same, the last frame's seconds field wrong |
| `vdif/sample_mwa.vdif` | 5,440 | EDV 0, version 0, 8-bit complex, 2 channels |
| `vdif/sample_arochime.vdif` | 10,560 | EDV 0 (baseband's docstring says 1), 4-bit complex, 1,024 channels, one sample a frame, reference epoch 0 |
| `vdif/sample_bps1.vdif` | 16,064 | EDV 0, 1-bit real, 16 channels |
| `vdif/sample_drao_corrupted.vdif` | 50,320 | corrupt headers; 5-bit complex with 8 channels, which the specification does not define, so the data stays words |
| `dada/sample.dada` | 68,096 | Effelsberg, `HEADER` first, 8-bit complex, 2 polarisations |
| `dada/sample_meerkat.dada` | 32,768 | MeerKAT, 8-bit real, `ORDER FTP`, cut short of its `FILE_SIZE` |
| `dada/sample_mkbf.dada` | 1,052,672 | MeerKAT MKBF, header sorted by key, 1,024 channels in heaps of 256 samples |

How it was checked:

- `radio_reference.py` reads both from the documents above with numpy, and
  the VDIF time with astropy (its epoch on TAI plus the seconds, back to
  UTC). 4,147 new facts in `tests/fixtures/radio/reference.tsv` (3,560 VDIF,
  587 PSRDADA): frame placement, every header field, the time, EDV 1 and 3
  fields, the table's shape, single codes and sums of runs of them, header
  keys by line, where the data starts and the rate. Regenerating the
  fixture added lines and changed none of the 1,541 before. All agree.
  Two PSRDADA key facts differed on the first run, and the template was not
  at fault: the test read the value as the tree shows it, which shortens a
  long one with `…`. It reads the value's bytes now.
- `the_values_basebands_tests_assert_are_what_the_templates_read` in
  `radio_real.rs` checks the literal values baseband's tests assert about
  these files (`vdif/tests/test_vdif.py`, `dada/tests/test_dada.py`) that a
  template shows: header fields and sizes, EDV, frame placement and the
  frame number and thread `find_header` lands on, times to the second,
  table shapes, sample codes, and the header keys read. All hold, first
  time. The 2-bit samples baseband asserts are its levels cast to int (-3,
  -1, 1, 3), which are codes 0 to 3 in order; its 1-bit samples are +1 and
  -1 for codes 1 and 0.
- Asserted values with nothing in a template to compare against: the 32 MHz
  sample rate of `sample.vdif` (see Left), the fraction of a second in the
  ARO CHIME time (it needs a frame rate), the PSRDADA start time
  2013-07-02T01:39:20 and the MKBF start time 2023-07-19T15:24:04 (computed
  from `UTC_START` and `OBS_OFFSET`, not shown), and the shapes of streams joined across
  threads or frames (one table a frame here). The other test files read
  (`vdif/tests/test_corrupt_files.py`, `tests/test_conversion.py`,
  `tests/test_file_info.py`, `tests/test_core.py`,
  `tests/test_sequential_baseband.py`) assert about writing, seeking,
  corrupting, converting and opening the files, and compare one reading
  with another; the literals among them are the MWA start time, already
  checked, and the format names `vdif` and `dada`, which the templates are
  picked by. None of those files names `sample_drao_corrupted.vdif`.
- The ARO CHIME file has reference epoch 0 and 514,629,935 seconds. Counting
  the four leap seconds since 2000 gives 2016-04-22T08:45:31, which is
  baseband's time to the second; without them it would be 08:45:35.

`cover_probe`, bytes the annotation spans name, whole file and in windows:

| File | Before (first VDIF commit) | After |
|---|---|---|
| `vdif/sample.vdif` | 3, windows 63,868 | 80,512 (100%) |
| `vdif/sample_vlbi.vdif` | 3, windows 63,868 | 80,512 (100%) |
| `vdif/sample_mwa.vdif` | 3, windows 395 | 5,440 (100%) |
| `vdif/sample_arochime.vdif` | 3, windows 978 | 10,560 (100%) |
| `vdif/sample_bps1.vdif` | 3, windows 13,863 | 16,064 (100%) |
| `vdif/sample_drao_corrupted.vdif` | 3, windows 39,229 | 50,320 (100%) |
| `dada/sample.dada` | 0 (no template) | 68,096 (100%) |
| `dada/sample_meerkat.dada` | 0 (no template) | 32,768 (100%) |
| `dada/sample_mkbf.dada` | 0 (no template) | 1,052,672 (100%) |

The VDIF hole was the annotation column, not the template: a field read low
bit first that crosses into the next byte and ends inside it (the 30-bit
`seconds`, the 10-bit `thread_id`) left one gap from there to the end of the
file. Each header word is now an inline structure, one row, the way WebP's
VP8 and VP8L headers are declared. The column walker in `listing.rs` still
has the hole for such a field outside an inline structure. Other templates
were not searched for one.

Each word's row reads as its fields, for example `seconds 14363767`,
`frame 0 within the second · epoch 2014-01-01`, `frame length 5,032 bytes ·
1 channel · version 1`, `station 65532 · thread 1 · 2 bits per sample · real
data` and `sample rate 16,000,000 Hz · EDV 3`. `16-byte header` and `invalid`
show only when set. The values worked out from a word (`frame_bytes`,
`channels`, `bits_per_sample`, `sample_rate_hz`) are fields of that word.

### LOFAR beamformed HDF5 (added 2026-12-22)

`*_bf.h5` has the metadata and `*_bf.raw` has the samples, with no header.
The HDF5 file names the `.raw` in an external data files message. Opened
alone, the `.h5` says which file its values are in. Opened as a folder, both
files read as one dataset through the template `hdf5zip`, which works for any
HDF5 file with external storage, not only LOFAR's. The byte order and the
sample type come from the HDF5 datatype.

Samples are in the collection's `lofar/` (two observations from DAL's
examples, 2011 and 2012, both big-endian), `hdf5/external-two-files/` and
`hdf5/external-two-folders.zip`.
`hdf5_external_real` checks 600 facts from h5py
(`tools/hdf5_external_reference.py`). `L30042`'s `.raw` is shorter than its
dataspace says, and the rows it does have are read.

Three things about these files that a reader can get wrong, each with a
dataset in `external-two-folders.zip`:

- The list of external files and the datatype can be in a continuation block of
  the object header, before or after the layout message. Six files are enough.
  `StructDef::continued_at` says where a list goes on, and `Expr::Sibling`
  searches all of its blocks.
- A dataset can be resized after it is made. The layout message keeps the old
  size, so the size comes from the dataspace and the datatype.
- Two HDF5 files in different folders can each have an external file of the
  same name.

Not read: a user block, the `external_prefix` setting, a committed datatype,
and variable-length elements, whose bytes in the external file are references
into the HDF5 file.

### PRESTO (added 2026-12-22)

`.pfd` (folded profiles), `.mask` and `.stats` (rfifind), `.inf`
(observation details, text), `.dat` (32-bit float samples) and `.fft` are
read. No document describes them, so the layouts are from PRESTO's C source,
which was read as text and not run. `tools/presto_reference.py` has numpy
readers written from the same source, and `presto_real.rs` checks their
facts: 2,071 in the collection's `presto/`, and 867 more in three larger
`.pfd` files when `QUBERO_PRESTO` names the folder they are in. 143 of them
are values prepfold wrote itself, in the `.bestprof` files.

`.dat` and `.fft` have no header, so they are recognised by name and by
their values being plausible floats.

The `.mask`, the `.stats` and the big-endian `.pfd` in the collection are
synthetic, made by `tools/make_presto_samples.py` in the samples repository:
no real one was found.

## Left

### Things to fix in what was done


- The `DATA` column's `TUNITn` (`Jy` in both Parkes files) is not shown on
  the sample table, on purpose: the samples are the digitiser's levels until
  `DAT_SCL` and `DAT_OFFS` are applied. Once they are applied, the unit
  belongs in `TableShape::units`.
- The time column of the sample table counts from the start of the `DATA`
  cell, which is one row of `SUBINT`. The row's own start is `OFFS_SUB -
  TSUBINT/2`, in the row's cells.
- `DAT_SCL` and `DAT_OFFS` are shown as columns but not applied to the
  samples. For 1-bit and 2-bit data they are usually 1 and 0.
- No frequency-against-time picture. Nothing in the overview draws a 2-D
  image from a run of samples yet; the table is the view.
- Bitshuffle with zstd blocks (client data compression 3) stops the walk with
  a message. No sample uses it.
- The chunk panel calls `lz4_flex` directly, as it calls `miniz_oxide` for
  deflate. It is a panel step with sizes, not a traced codec: nothing shows
  the LZ4 sequences of a block, or the transposed bit rows.
- `radio_real` reads each whole file into memory, 1.2 GB for the largest.
- `SIGNINT = 1` is read for 8-bit samples only. Whether 1, 2 and 4-bit
  samples are ever written signed is not known here; no file says so.
- GUPPI and PUPPI (Green Bank, Arecibo) write `AABBCRCI` and `IQUV` search
  data with `SIGNINT 0` and yet store CR and CI, or Q, U and V, as signed
  bytes, and AA, BB or I unsigned (psrfits_utils reads them that way, by the research notes). For
  those files Qubero's `u8` reading of the cross products is wrong. No such
  file was at hand. The `BACKEND` card is what tells them apart; a quick
  test is the byte mean of product 2: near 127.5 is offset binary, bytes
  piled near 0 and 255 are signed.
- PRESTO (by the research notes; its source was not read here) reverses the order of the 8 samples in each byte for `TELESCOP
  'Parkes'`, `BACKEND 'FB_1BIT'`, the backend of `PH0037_01711.sf`. The
  correlation test above (`psrfits_bit_order.py`) found that file top bit
  first, as Qubero reads it. The two disagree and nothing here settles it;
  a 1-bit file with a known pulsar in it, folded both ways, would.
- In the UWL file `DAT_FREQ` and `DAT_WTS` are `NCHAN * NPOL` long and only
  the first `NCHAN` are filled; the rest are 0. They are shown as the file
  has them.
- `NSUBOFFS` (rows in earlier files of the same observation) is not a fact
  of the table, and the time column does not add it.
- Apollo (UWL from April 2025) and Boreas (CryoPAF) headers were not seen;
  the CryoPAF files are embargoed. Fold-mode `.rf`, `.cf` and `.FTp` files
  were not tried.

### SIGPROC filterbank (`.fil`)

Read; see Done. Left:

- 1, 2 and 4-bit samples stay bytes. No file of those widths was at hand
  (Breakthrough Listen writes 32 and 8), and the order inside a byte has
  to be checked against one, the way `psrfits_bit_order.py` checks PSRFITS.
  sigproc's own `pack`/`unpack` are the reference to read first.
- `npuls` and any keyword not in the lists in `sigproc.rs` ends the header
  there, and the rest of the file reads as `Unread`.
- `FREQUENCY_START` ... `fchannel` ... `FREQUENCY_END` is read as records,
  and the channel frequencies it lists are not used for column names.
- A file of 45,056 channels and 4 IFs is a table of 180,224 columns, named
  `IF 0 channel 0` to `IF 3 channel 45055`. PSRFITS `NPOL` names them the
  same way, `pol 1 channel 4`, unless `POL_TYPE` names them (see Done).
  SIGPROC has no card that names its IFs. That a SIGPROC time
  sample is every channel of IF 0 and then every channel of IF 1 is from
  memory of sigproc's writer; no reference or real multi-IF file checked it.
- A table's time column changes unit with its length, and a copy or an
  export of the table carries the same unit in its heading: `time (ms)`.
- A table both too wide to draw across (over 4,096 columns) and too long to
  turn (over 1,000 rows) is drawn across, and will be slow or fail.
- `telescope_id` and `machine_id` are numbers, not names.

### GUPPI raw voltages (`.raw`)

Read; see Done. Left:

- The order of 2-bit values inside a byte (top bits first) is taken from
  blimpy's `unpack_2to8`, from memory, and nothing in the data checked it:
  reversing it only swaps which polarisation is which and real with
  imaginary. A file with a known tone in one polarisation would settle it.
- 4-bit samples stay bytes.
- With `DIRECTIO = 1` the data is padded to a multiple of 512 bytes too,
  from memory of rawspec. The synthetic file has a `BLOCSIZE` of 512, so the
  question does not come up in it; no real direct-I/O file was at hand.
- The table is one channel of one block. Nothing joins a channel across
  blocks, and `OVERLAP` samples, repeated at the start of a block, are read
  as samples like any other.
- The codes are shown as codes, 0 to 3. blimpy maps them to +40, +12, -12
  and -40.

### VDIF (`.vdif`)

Read; see Done. Left:

- The codes are shown as codes. The specification gives the encoding
  (offset binary) and no levels. baseband maps 2-bit codes to -3.316505, -1,
  1 and 3.316505 and notes that mark5access uses 3.3359; 4-bit to `(code -
  8) / 2.95`; 8-bit to `(code - 127.5) / 35.5`. The field's hover cites the
  2-bit levels and nothing applies them.
- The table has no rate. Only EDV 1 and 3 write one, and baseband doubles
  it for real data (its `sample_rate` for `sample.vdif` is 32 MHz against
  the 16 MHz in the header). Which reading is right was not settled from a
  primary source.
- The frame time is the second the frame is in. The frame starts `frame_nr`
  frames later, and frames a second need the rate above.
- One table a frame. Threads are not joined into one stream, nor frames of
  one thread across seconds.
- The `invalid` bit is shown and the frame is still read as data.
- `station_id` is a number. baseband reads it as two letters when the high
  byte is from 0x30 to 0x7F (`mw` for the MWA file); the hover says so.
- EDV 1's `das_id` is 8 bytes, not text. EDV 2's `sync_identifier`: the
  ALMA description gives 0xA5AE5 and baseband's default is 0xa5ea5; the
  hover gives the ALMA value. EDV 4's mask words are high then low, from its
  description; no EDV 4 file was at hand. EDV `0xab` (Mark 5B frames inside
  VDIF) stays plain words.
- A width that is not a power of two is read word by word only with one
  channel; with more, the specification does not say, and the data stays
  32-bit words. No real file of such a width with one channel was at hand;
  the unit tests make them.
- A file not named `.vdif` is not recognised: VDIF has no signature, and
  the header check is only trusted with the name. Where the second frame
  is past the 36 KiB sniff window, or the file is one frame, the check is
  only version 0 or 1 and a frame length that fits: the review found four
  files in the collection (`cameraraw/canon-eos-40d-sraw2.cr2`,
  `firmware/portapack-mayhem_n_260825.bin`, the two `pico/*.uf2`) that
  would read as VDIF if renamed `.vdif`. The second header is compared on
  header length and version only, since sections 12.1 and 12.2 let threads
  differ in station and frame length.
- Complex samples of exactly 16 bits a part are packed two to a word.
  Section 9.2 says ">16" in one sentence and ">=16 ... two adjacent words"
  in the next; this reads the second as a typo. Not settled.
- `sample_rate_hz` shows the header's rate, which baseband doubles for real
  data (above).
- Four kinds of thing are called a word (`Word 0` to `Word 7` in the
  header, `Word` and `Words` in the data, `Sample words`), and `unused` names
  spare header bits, trailing bytes and a data word's top bits.
- Leap seconds come from the crate's table, which ends at 2017-01-01. A
  later leap second needs a row there.

### PSRDADA (`.dada`, `.sub`, `.hdr`)

Read; see Done. Left:

- Only 8-bit samples with `NCHAN 1`, and MeerKAT's MKBF heaps, are read as
  samples. Any other file with more than one channel stays bytes: baseband
  reads those as time, polarisation, channel, the header does not say so, and
  no such file was at hand. Other widths stay bytes; baseband reads none.
- MKBF heaps are read when `NBIT` is 8, `NDIM` is 2 and `RESOLUTION` is
  `NPOL` x `NCHAN` x 512 bytes. The order inside a heap is baseband's, and the
  sample's own power shows it (`tools/dada_sample_order.py`): it follows the
  band for 1,024 runs of 256 samples, then starts again. That the real part
  comes before the imaginary one, and that heaps follow each other in time,
  is baseband's word only: the sample is one heap. Each channel of each heap
  is a table of its own, so nothing shows one channel across heaps, or one
  moment across channels.
- The layout keys are compared as text (`NBIT 8`, `NPOL 1` to `4`), so `8.0`
  or `unset` leaves the data as bytes. A `TSAMP` that is not a number leaves
  the table without a rate. An `HDR_SIZE` that is not a number stops the
  read at the padding, with the reason, and the lines end at the first NUL.
  A numeric one is read first (`hdr_size_line`, from the `HDR_SIZE` text in
  the first 4096 bytes), so the lines end there even when the padding is
  blanks, as baseband reads it.
- `sample_meerkat.dada` is a table of interleaved polarisations, shape
  (14336, 2), as baseband reads it. Its header says `ORDER FTP`, "only
  capturing one polarisation", and `HEAP_NBYTES 4096`, which could mean a
  block of 4,096 bytes for each. The samples say otherwise
  (`tools/dada_sample_order.py`): even and odd bytes have different spreads
  (14.2 and 16.4), and a byte is correlated with the one two places on (0.32)
  and not with its neighbour (-0.03). So two streams alternate byte by byte.
  That they are the two polarisations is the header's `NPOL 2`.
- An indented `# comment`, or a blank line ending in CR LF, reads as a line
  with an empty key; with CR LF endings every line's `rest` holds the CR.
- `UTC_START` is text, not a time, and the time of the first sample
  (`UTC_START` plus the time `OBS_OFFSET` bytes of data take, as baseband
  works it out: 2013-07-02T01:39:20 for `sample.dada`) is not shown.
- The annotation column shows the header as one entry, `lines`, the way it
  shows any long run of records; the field tree has each line.
- An MWAX subfile (`MWAX_SUB_VER` in its header) reads its header and leaves
  the metadata block and voltage blocks as bytes. The keys were taken from
  the mock subfile `mwax_mover` writes for its own tests
  (`write_mock_subfile` in `src/mwax_mover/fits/subfile.py`): `NBIT 8`,
  `NPOL 2`, and no `NCHAN` or `NDIM`. No real `.sub` was seen.
- A VCSBeam `.hdr` beside a VDIF file reads as "PSRDADA header". None was
  seen; the name rule needs only an `HDR_SIZE` line.

### What space-eels' data sources deliver (checked 2026-12-10)

Every binary file in space-eels' `data/` on that day sniffed as a template
Qubero has: 521 PSRFITS, 218 HDF5, 27 npy, 3 SIGPROC, 1 GUPPI raw, and the
`.npz` and `.tar.gz` files. The rest are text (CSV, TSV, `psrcat.db`). The
catalogue services it queries (VizieR, SIMBAD, NASA Exoplanet Archive, CSIRO
`psrdavo`) are asked for CSV, so no VOTable or FITS table arrives.

What each planned source delivers, from the archive's own documents unless
marked. When this was written no template below was started and none had a
sample in the collection. VDIF and PSRDADA have had both since 2026-12-11,
and PRESTO and LOFAR's pair of files since 2026-12-22. No sample was found
for the two MWA voltage formats.

| Source | Format | Read now | Sample and reference reader |
|---|---|---|---|
| Parkes archive: multibeam, 70 cm (P050), HTRU, SUPERB, UWL, CryoPAF | PSRFITS search mode `.sf` only. No PSRDADA or SIGPROC is served. | Yes. Apollo (UWL from April 2025) and Boreas (CryoPAF) headers not seen: CryoPAF collections are closed until 2028. | |
| Parkes archive, same collections | PSRFITS fold and calibration: `.rf`, `.cf`, `.FTp` | As FITS; `DATA` keeps its `TFORMn` reading | Collection 43586 has `.cf` beside `.sf` |
| Green Bank GBNCC | PSRFITS search mode, 2-bit as archived (recorded 8-bit) | Yes | |
| GBNCC and LOTAAS pipelines | PRESTO `.dat`, `.fft` (float32) with `.inf` (text); `.pfd`, rfifind `.mask` and `.stats` | Yes, since 2026-12-22 | sigpyproc3 `tests/data/GBT_J1807-0847.{dat,inf,fft}` (MIT); PRESTO `tests/prepfold/goodfolds/*.pfd` (GPL-2.0). The C structs in PRESTO are the only definition of `.pfd` and `.mask`. Whether either survey hands these out is not confirmed. |
| LOFAR LOTAAS beams | PSRFITS search mode, 8-bit by the survey paper; a 2026 pipeline also handles 2-bit, in one tar per beam (secondary source) | Yes | |
| LOFAR beamformed observations (tau Boo, 55 Cnc, ups And) | HDF5 `_bf.h5` with the samples in a headerless `_bf.raw` named as external storage. Expected for these projects, not confirmed: the archive portal was down. | Yes, since 2026-12-22, when the two files are opened as a folder | DAL `examples/data/L63876_SAP000_B000_S0_P000_bf.{h5,raw}` and `L30042_...` (LGPL-3.0, from 2011 and 2012, so before the present correlator). The first `.raw` is shorter than its dataspace says. |
| MWA SMART, as recorded | Legacy VCS `.dat`, 4+4-bit complex, raw or recombined (in a tar per second) | No | No public sample. mwalib's tests generate their own. Delivered only to Pawsey's Setonix, with the Director's approval. |
| MWA voltages since May 2021 | MWAX `.sub`: a 4096-byte PSRDADA header, a metadata block, 160 voltage blocks | The header; the blocks stay bytes | No public sample. `mwax_mover`'s `write_mock_subfile` gives the header keys. |
| MWA beamformer output | PSRFITS search mode, 8-bit | Yes | |
| MWA beamformer output, voltage beams | VDIF with a 4096-byte text `.hdr` beside it | Yes, since 2026-12-11 | baseband `baseband/data/sample_mwa.vdif` and five others (GPL-3.0), in the collection's `vdif/`; specification 1.1.1 at vlbi.org |
| Inside `.sub` and beside VDIF | PSRDADA header | Yes, since 2026-12-11 | baseband `sample.dada`, `sample_meerkat.dada`, `sample_mkbf.dada` (GPL-3.0), in the collection's `dada/` |

GPL and LGPL samples can be redistributed in the collection with their
licence named; `sources.tsv` already has a licence column.

Two things from this research are still open in what Qubero reads now:

- PRESTO reverses the samples of each byte for Parkes `FB_1BIT` files.
  Qubero's correlation check found `PH0037_01711.sf`, an `FB_1BIT` file, top
  bit first. One of them has the order of channels within a byte backwards,
  or PRESTO's reversal undoes a reversed channel axis. Not settled.
- GUPPI and PUPPI search files with four products store the cross terms as
  signed bytes while `SIGNINT` says 0 (`psrfits_utils`). Qubero reads them
  unsigned. No such file was at hand.

### LOFAR beamformed HDF5

- A `_bf.raw` opened alone matches no template. A row above the views names
  its `.h5` file and has a button to open the folder with both. It goes by the
  file's name (`lofarHeaderOf` in `folderzip.ts`), so a renamed file gets no
  row.
- An HDF5 file opened alone gets the same row (`web/src/lonefile.ts`) when
  datasets have their values in external files, or are virtual datasets with
  sources in other files. `hdf5_other_files` finds them by the bytes of their
  messages in the first 16 MiB, so opening does not read the whole group tree.
  Virtual datasets are named and counted, and not read: a folder with their
  source files opens as a list of files. External links get no row.
- The report's by-type totals miss `L63876`'s values.
- Both samples are big-endian and older than the present correlator. The ICD
  (`LOFAR-USG-ICD-003`, on web.archive.org) allows either byte order and does
  not mention the `.raw` file. A little-endian file was not seen.
- A `.zip` over 1 MiB that was made elsewhere can open as a plain ZIP.
- An HDF5 file with 1,500 datasets that were never written takes about a
  quarter longer to read in full than before (7.3 s against 5.7 s in a debug
  build), because each dataset's type is now looked for in the later blocks of
  its object header too.

### PRESTO

- Wanted: a `.mask` and a `.stats` written by rfifind, any big-endian file,
  and a `.pfd` from before the sky position was recorded.
- `.cand` from accelsearch is not read. It has no header, its record is 88 or
  80 bytes depending on the machine, and no public sample was found. For
  accelsearch 2.1 or later the 88-byte record might be told by
  `zerr = 4 * rerr` and `werr = 40 * rerr`, which is untested.
- A `.pfd` with extra bytes after its last profile, or one cut short before
  the statistics, is not recognised.
- A `.dat` is recognised by its values, so a `.dat` of 32-bit Unix times, or
  of 16-bit samples that stay near 8,192 or 12,000, can be taken for one.
- The number of on/off pairs in an `.inf` is read when it is a whole number.
  Values keep the spaces at their end.
- A mask with more than 100,000 intervals is slow to open.
