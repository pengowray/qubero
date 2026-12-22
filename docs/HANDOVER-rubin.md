# Handover: reading files from the Vera C. Rubin Observatory

Written 2026-10-21. What Rubin publishes, what Qubero already reads of it, and
three pieces of work, each written so it can be handed to a session. Piece 1
(Avro and Rubin alerts) and Piece 2 (the afw layout inside FITS) are done.
Piece 3 (Parquet catalogs) is done except for columns that hold arrays.

Samples are in `qubero2-extras/rubin`, with `sources.tsv` giving each file's
source URL, licence and SHA-256. The Rubin alerts have also been in the sample
collection, in `qubero-samples/avro`, since Piece 1. The two DP2 images,
`visit_image.fits` and `difference_image.fits`, stay outside the collection
because they have no licence. The three afw test files from Piece 2
(GPL-3.0-or-later) are in `qubero-samples/fits` since 2026-12-23, with
`afw_reference.tsv` giving what astropy reads from them.

## What a person with "a file from Rubin" most likely has

1. **An alert** (Avro). Public, no proprietary period, redistributed by brokers.
2. **A science image** from the Butler or the Rubin Science Platform:
   `visit_image`, `difference_image`, `deep_coadd`, `template_coadd`. FITS in
   the LSST Science Pipelines' own layout (afw). DP1 and DP2 need data rights.
3. **A catalog** (Parquet): Object, Source, ForcedSource, DiaSource, Visit.
4. **A raw camera file** (FITS, one detector each). Mostly staff and
   commissioning users.
5. The tail: healsparse maps (FITS), HiPS tiles and MOC (FITS), the Butler
   registry (`gen3.sqlite3`), QuantumGraph files (`qgraph4` magic, LZMA JSON),
   the newer `lsst.images` FITS layout (no sample yet).

## Done

| What | Commit |
|---|---|
| A quoted FITS string whose closing quote is in column 80 failed with "field extends beyond its parent". Rubin's table headers have dozens (`TDOCn`). | 728d1ee7 |
| `HIERARCH` cards read as the long keyword, the value and the comment, and the card is labelled with the long keyword (`ARCHIVE_ID_PSF`, `LSST CALIB RUN BIAS`). A lookup by the long keyword finds them since Piece 2 (`card_at("ARCHIVE_ID_PSF", ...)`). | 728d1ee7 |
| Each HDU is labelled with its `EXTNAME`: a visit image reads `[1] IMAGE`, `[2] MASK`, `[3] VARIANCE`, `[4] ARCHIVE_INDEX`, `[11] SkyWcs`. | 728d1ee7 |

Already fine before this, checked on the DP2 visit image: `RICE_ONE` (CFITSIO's
alias for `RICE_1`), `SUBTRACTIVE_DITHER_2` with `ZDITHER0`, `Q` (64-bit)
heap descriptors, `GZIP_2` masks. Every Rubin FITS sample reads with no
errors in any node (`CHECK_TREE_ALL=1 check_tree ../qubero2-extras/rubin - 7`),
except the gzipped LATISS raw (see the unpack cap below).

## Piece 1: Avro, and Rubin alerts

**Done 2026-10-23**, merged into main 2026-10-26: a new `avro` template
(`avro.rs`, `avro_schema.rs`, `avro_alerts.rs`). Both Rubin alert samples and
six generated container files read with every value matching
fastavro 1.13.1 (1,952 values, `crates/core/tests/avro_real.rs`), and the
cutouts open as FITS.

**Two shapes on disk.**

- **Object container file.** `Obj\x01`, a metadata map (`avro.schema` as JSON,
  `avro.codec`), a 16-byte sync marker, then blocks: a count and a byte size
  (both zigzag varint longs), the block's data, the sync marker again.
- **Confluent wire format.** One byte `0x00`, a big-endian int32 schema ID,
  then one Avro record with no schema in the file. This is what is on the
  Kafka stream and in the alert archive (gzipped there, as
  `v2/alerts/{first 6 digits}/{id}.avro.gz`). Schema ID is
  major × 100 + minor, so 0x384 = 900 = schema 9.0, 1101 = 11.1.

**What reads.**

- The header's map, with `avro.schema` read as JSON and `avro.codec` as text.
  Each block's data is a `Ty::Schema` of kind `avro block`, built from the
  codec entry: null, deflate, snappy (with the CRC-32 after each block taken as
  a check over what it unpacks to), zstandard, bzip2, xz. A codec Qubero has no
  decoder for leaves the block as bytes with the codec named.
- Every block's sync marker is checked against the header's (a `Valid::Expr`
  comparing the two 16-byte runs eight bytes at a time with `PeekIn`, since a
  run of bytes is not a number in an expression).
- Records through the schema. Every named type (record, enum, fixed) is a
  `Ty::Schema` keyed by its full name, wherever it is used, so a type that
  names itself reads like any other. Namespaces resolve as the specification
  says, falling back to the bare name. Records carry the schema's `doc`
  strings as field docs; a long with a timestamp logical type gets
  `Time::unix_millis/micros/nanos`. Other logical types read as the type
  underneath, as the specification says a reader that does not know them
  should.
- Arrays and maps in blocks, negative counts with their byte size included,
  ending at the zero block. A union is a structure of `branch` (an enum of the
  branch types) and `value`, typed `null or string` and so on; null is an
  absent field.
- Every non-empty `bytes` value is a `Codec::Stored` run, so it opens as
  whatever it sniffs as. A Rubin cutout opens as FITS this way.
- A framed record's schema comes from the bundled alert schemas: all 100
  `.avsc` files of versions 3.0 to 11.2, byte for byte from `lsst/alert_packet`
  at `eb8d19e65416c3fb378f00d350f388fe8cb2df42` (updated 2026-12-10 for 11.2), in
  `crates/core/formats-avro/alert_packet` with its `LICENSE` and `COPYRIGHT`.
  `node tools/alert_schemas.mjs` fetches them and writes the table; change its
  `COMMIT` to update, then change the version range in the Avro entry of
  `about.rs`, which a test checks. A version is resolved the way `Schema.from_file` does it:
  the `.alert.avsc` file, then the file named after each type it uses and does
  not define. An ID with no bundled schema reads the header and leaves the
  record as bytes, saying which versions Qubero has. The notices entry is in
  `tools/notices-extra.md`, with the GPL-3.0 text.
- Recognition: container files by `Obj\x01`. A framed alert only when the file
  is named `.avro` and the ID after the zero byte is a bundled one
  (`BY_EXTENSION` in `recognise.rs`); the web passes the name already.
- An alert from the archive, `.avro.gz`, opens as an alert since 2026-12-10
  (1a6d2471). The gzip's stream is given the name in the gzip header when
  the gzip has one member and the header has a name, and otherwise the
  outer file's name less `.gz`. An archive alert has one member and no name
  in its header, so its stream is called `<id>.avro`. `template_for` in
  `eval/mod.rs` picks the template by that name's extension.
- The Template panel says what each of those names is made from, on the field
  that holds the file: `embedded file, filename = the xz file's name with .xz
  removed or .txz changed to .tar, or none for any other name`. The test
  `every_embedded_file_clause_reads_as_chosen` has all nine.
- `about.rs`, `web/src/filetype.ts` and `web/src/identity.ts` have Avro.

**Reference values.** `tools/avro_reference.py` (fastavro, cramjam and
backports.zstd in `~/.venvs/qubero-samples`) writes every value of every
record at its path, with logical types switched off. The collection's
`avro/` folder has the two Rubin alerts, six files from its
`tools/make_avro_samples.py` (every Avro type, one codec each, four blocks),
and `reference.tsv`. The two Ampel files in extras also read without errors;
they are not in the collection (not Rubin production data, licence unclear).

**Left.**

- Array and map items are under their block: `prvDiaSources` item 3 is
  `value / [0] / items / [3]`. One flat list across blocks would need a gather
  over every block's items.
- A union is one level deeper than its value in the field tree. The linear
  views fold it (`contents` is `value`), the tree does not.
- A bytes value holding a decimal is a stored run like any other bytes, and
  the decimal is not worked out.

## Piece 2: the afw layout inside FITS (images)

**Built 2026-10-23**, merged into main 2026-10-26. Checked
against astropy on `visit_image.fits`, `difference_image.fits`,
`exposure-version-2.fits` and `archiveImportTest.fits` by
`crates/core/tests/afw_real.rs`, whose reference values
`tools/afw_reference.py` writes to `qubero2-extras/rubin/afw_reference.tsv`.

**HDUs.** 0 is an empty primary. 1 to 3 are `IMAGE`, `MASK`, `VARIANCE`
(`EXTTYPE` and `EXTNAME`, `INHERIT = T`). Then `ARCHIVE_INDEX`, then one
`ARCHIVE_DATA` binary table per kind of persisted object. In DP2 the image and
variance are `RICE_ONE` with `SUBTRACTIVE_DITHER_2`, the mask `GZIP_2`; afw
adds its own `UZSCALE` card. All four afw samples have `EXTTYPE = 'MASK'` on
the mask HDU and `EXTTYPE = 'ARCHIVE_INDEX'` on the index HDU, including
`exposure-version-2.fits`, whose HDUs have no `EXTNAME`.

### What reads now

In the tree, with the FITS template:

| What | Code |
|---|---|
| **Long keywords.** A lookup for a keyword longer than eight bytes, or with a space in it, compares the text of each `HIERARCH` card's keyword: `card_at("ARCHIVE_ID_PSF", ...)` finds the card `HIERARCH ARCHIVE_ID_PSF = 417`. An unquoted `HIERARCH` value that starts with a digit, a sign or a decimal point is read with the same fields as a `BZERO` value (`text`, and `parts` with `int`, `frac` and `exp`), so `body.value.parts.int` is the integer 417. | `fits.rs` `card_at`, `fits_cards.rs` `hierarch_value` |
| **Masks.** The data of an HDU whose header says `EXTTYPE = 'MASK'` has the type `Mask planes[]`. Each pixel is a flags value whose bit names come from that header's `MP_<NAME> = <bit>` cards, including `HIERARCH` ones: 17 names in the DP2 visit image, 26 in the difference image, 9 in `exposure-version-2.fits`. A pixel of 32800 shows as `DETECTED\|SPIKE`. | `fits.rs` `mask_pixels`, `fits_afw.rs` `Planes` |
| **Compressed masks.** For a tile-compressed mask, the tile panel shows each decompressed pixel followed by the names of its set bits: `32800 (DETECTED\|SPIKE)`. To find the names, `fits_tile::Cards::parse` now reads `HIERARCH` cards, which it skipped before; it skipped 10 of the visit image's 17 plane names. | `fits_tile.rs` `Cards::mask_planes`, `Tile::text` |
| **The archive index.** The data of an HDU whose header says `EXTTYPE = 'ARCHIVE_INDEX'` has the type `Archive index`. Each row is an `Entry` labelled with the class in its `name` column, so the PSF's row in the visit image is labelled `[417] PiffPsf`. Each row also has a field `component`, which names the part of the image (PSF, SKYWCS, PHOTOCALIB and so on) that the row's object `id` is, according to the primary header's `ARCHIVE_ID_<PART> = <id>` cards. Older files write `PSF_ID = <id>` with "archive ID" in the comment, and those count too. The `component` field is absent for rows whose `id` no such card names, such as the 411 `TransformPoint2ToPoint2` rows. | `fits.rs` `archive_entry`, `fits_afw.rs` `Components` |
| **Archive HDU names.** An HDU with no `EXTNAME` is labelled with its `AR_NAME` card: HDU 5 of `exposure-version-2.fits` is labelled `[5] SkyWcs`. | `fits.rs` `hdu` |
| **Where the names came from.** The Properties panel's Type row for a mask pixel says `from cards`, linking to the mask header's cards, and for a `component` field `from hdus[0].cards`, the primary header's. Before 2026-12-10 a mask pixel had no Type row, because the schema node is behind choices on `EXTTYPE` and `BITPIX` and the panel read only the declaration; and a `component` also named the index's own cards, because its key held where those cards start. The memo now keeps, for every node read as a schema, which schema and which build it was. | `eval/schema.rs` `schema_origins`, `Declared` |
| **Byte arrays in tables.** In a binary table that is not a compressed image, a heap array of bytes (a `PB` or `QB` column) is read by what it starts with. Bytes `0x80` then 2, 3, 4 or 5 are a Python pickle: the array is a stored run (`T::decoded` with `Codec::Stored`), and opening it in its own tab picks the pickle template, as a PNG inside a GRIB message does. In the visit image that is the 117,321-byte PiffPsf. Bytes that are all printable ASCII, tabs and line ends are UTF-8 text: the 411 AST transforms and the YAML summary statistics in HDU 8, and the two AST WCS objects in HDU 11. Any other bytes stay a `u8[]` array. Compressed images' tiles always stay `u8[]`. | `fits.rs` `blob` |

**Lookup cost.** Measured on the visit image's primary header (751 cards) in
a release build. A lookup for a keyword of eight bytes or fewer runs the
same search as before this work: the first such lookup takes 2.0 ms and each
later one 0.075 ms. A lookup for a long keyword searches a second index, of
the `HIERARCH` keywords. The first long-keyword lookup in a header takes
5.0 ms if no lookup has read the header yet, and about 3 ms if a short
lookup already has; each later one takes 0.03 ms.

**Sweeps.** `CHECK_TREE_ALL=1 check_tree <dir> - 7`, release build, before
and after this work: `qubero-samples/fits` reads all 14 files with no errors
both times (1.9 s, then 1.35 s); `qubero2-extras/rubin` has the same one
known error both times, the gzipped LATISS raw over the unpack cap (20.9 s,
then 9.3 s). The visit image alone went from 5.1 s to 1.4 s, because each
text byte array is now one node instead of one node per byte.

**Fixed on the way: scaled images cut a file short.** Before this work, a
`BSCALE` or `BZERO` card written in the standard fixed format, such as
`BSCALE  =                    1 / default scaling factor`, failed to read.
In that format the value field ends one space after the last digit, and the
check for digits after a decimal point read the byte after the end of the
field. The image HDU with that card then failed, and the list of HDUs ended
there without an error: `archiveImportTest.fits` read as 2 of its 6 HDUs, on
main as well. Any FITS file with a scaled image written this way was cut
short at that image.

**IR additions.** No new variants of `Ty` or `Expr`. `Expr::tagged_text` is
a new constructor that makes a tagged lookup with a fixed `Tag::Text` label;
before, the evaluator made a `Tag::Text` only from a `Tag::ComputedText`.
The mask planes and the components are two `Ty::Schema` builders in
`fits_afw.rs`, the same mechanism the ASDF template uses for its blocks. The
mask builder suits any format whose header names the bits of its data.
Their keys held where the HDU's cards start and how long the file is, to
keep one mask's build apart from another's, which two FITS files of the same
length inside one container would not have been. Since 2026-12-10 the
evaluator keeps each build by the field its walk starts from as well as by its
key, and the keys say only what the builders read from them: the mask's pixel
width and whether it is signed, and nothing for the components.

### Left

- **A link from an index row to the table rows it describes.** An index row
  says which rows hold its object: rows `row0` to `row0 + nrows - 1` of the
  table in HDU `(AR_HDU - 1) + cat.archive`, counting HDUs from 0. `AR_HDU`
  is a card in the primary header and `cat.archive` a column of the row.
  That HDU comes after the index, but an expression in an index row can
  still reach it: from row 0 of the visit image's index,
  `E::start_of(E::elem_field("hdus", E::lit(8), &["cards"]))` comes to
  371,520, where HDU 8's cards start, and a value inside those cards reads
  too (tried and reverted, 2026-10-23). Two ways to build the link:
  1. **As bytes, with what exists today.** A field of the index row that is
     an `At` with `Anchor::Space`, landing at
     `start_of(hdus[n].data) + row0 × NAXIS1`, where `n` is
     `(AR_HDU - 1) + cat.archive` and `NAXIS1` is the target HDU's own row
     width. `AR_HDU` comes from `hdus[0]`'s cards and `NAXIS1` from
     `hdus[n]`'s, both with `E::tagged_in_by` over an
     `E::elem_field("hdus", ..., &["cards"])`, comparing `keynum`. The field
     covers `nrows × NAXIS1` bytes. The cursor can follow it, but the target
     rows show as bytes, not as the target table's columns.
  2. **As typed rows.** Reading the target rows as columns needs a type
     whose expressions are evaluated in the target HDU, because that HDU's
     own cards describe its columns, and a field placed from the index row
     looks up cards in the index HDU. Neither of these exists: an `At` that
     evaluates its inner type in the frame of the HDU it lands in, or an
     overlay node that shows a node already read elsewhere in the tree. The
     origins panel already names, for each heap array, the descriptor that
     placed it, which is close to the second.
  Either way the link also needs `cat.persistable`, which orders the pieces
  of one object across tables (a value of -1 means the object was saved
  with no data), and has to handle one HDU that holds several classes with
  the same columns: HDU 8 of the visit image holds `TransformPoint2ToPoint2`,
  `PiffPsf` and `ExposureSummaryStats`.
- **Masks with `BZERO` or `BSCALE`.** Their pixels keep the reading every
  scaled image has, the stored integer and its scaled value, and their bits
  have no names. `archiveImportTest.fits` has one: an unsigned 16-bit mask,
  stored as signed integers with `BZERO = 32768`, so the top bit of the
  stored integer is the opposite of the top bit of the value. Naming the
  bits of the scaled value needs `Ty::Flags` over a computed number, and
  `Ty::Flags` can only name bits of the bytes it covers.
- **A short keyword written as a `HIERARCH` card**, such as
  `HIERARCH PSF_ID = 1`, is not found by `card_at("PSF_ID")`, which
  searches only the eight-byte keywords. afw writes `PSF_ID` as an ordinary
  card, so nothing needs this yet. Falling back to the `HIERARCH` index on
  every failed lookup would build that index in every HDU, since most
  headers lack `BZERO`, `TZEROn` and other keywords the template looks up.
- **Text detection is ASCII only.** A YAML byte array with non-ASCII UTF-8
  in it stays `u8[]`.
- **The tile panel** shows plane names only inside the pixel values. A list
  of all the mask's planes, or of the bits of the pixel under the cursor,
  needs a new field in the panel's data (`ExplainDto::Tile`).
- **Pickles show as text in the tree.** Inside the tree the pickle's stored
  run is read as `DecodedText`; only opening it in its own tab reads it as a
  pickle. Reading it as a pickle in the tree needs the FITS template to
  register the pickle template's `Op` type and its deducer.
- **Coadds** (`deep_coadd`, `template_coadd`): no sample yet. Their
  `COADD_INPUTS` component should get a `component` field like the others.

**Samples.** `visit_image.fits` and `difference_image.fits` (real DP2, no
licence: keep in extras), `exposure-version-2.fits`, `archiveImportTest.fits`,
`ticketdm26260.fits.fz` (afw test data, GPL-3.0-or-later from source headers).

## Piece 3: Parquet catalogs (smallest)

Written by the Butler's `ParquetFormatter`. File-level metadata keys:
`lsst::arrow::rowcount`, `table_meta_yaml` (astropy YAML), `pandas`,
`lsst::arrow::len::<col>`, `table::len::<col>`, `lsst::arrow::shape::<col>`,
`lsst::arrow::astropy_pandas_index`, `ARROW:schema`. Per field: `description`
and `unit`. Snappy, row groups near 1 GB. Schemas are Felis YAML in
`lsst/sdm_schemas`.

No downloaded sample has the `lsst::arrow` keys: `testSSObjects.parq` has
pandas metadata only, and the Fink file is a Spark flattening of the alert
schema. So since 2026-12-10 `tools/make_butler_parquet.py` writes two with
Rubin's own code (`lsst-daf-butler`'s `astropy_to_arrow`, `pandas_to_arrow`
and `compute_row_group_size`, then `pq.write_table`, which is all
`ParquetFormatter.write_local_file` does), every column of DP1's `DiaSource`
and `Visit` from `sdm_schemas`' `dp1.yaml`, values made up:
`qubero2-extras/rubin/dp1_DiaSource.parquet` and `dp1_Visit.parquet`.

**What reads (2026-12-23).** The design is in `docs/DESIGN-rubin-parquet.md`;
it is built, apart from what its section 4 leaves out.

- A footer's key-value pairs are labelled with their keys: `[0] pandas`,
  `[2] ARROW:schema`. Schema elements and column chunks are labelled with
  their columns, a nested column by its whole path
  (`[1] phoneNumbers.phone.number`), in the footer and in the file.
- `pandas`, Spark's `org.apache.spark.sql.parquet.row.metadata` and `geo`
  read as JSON. A value that is not JSON reads as its text, with a mark that
  gives the address where it goes wrong.
- `ARROW:schema` decodes from base64 to the Arrow schema message. A column in
  it reads on one line as its Arrow type (`FloatingPoint · nullable true`),
  and its `custom_metadata` pairs as their values (`[1] unit  d`).
- A column chunk in the file has the unit and description its column has in
  `ARROW:schema`: as rows under it in the Listing, as its value in the At
  cursor panel (`unit deg · Position in right ascension.`), and in the page
  panel. `column_note` in `arrow.rs` is the lookup, and an expression's path
  can go from a decoded field into what it unpacks to (`descend_stream` in
  `eval/expr.rs`). A unit that cannot be read,
  because the schema is damaged, is left out. A nested column has its top-level
  column's unit, and the footer's own entry for a chunk shows none, because
  the key-value pairs are written after it.
- A decoded stream has a placement walk of its own, so the offsets inside a
  FlatBuffers schema cost the file's walk nothing.

- A column chunk's own row in the Listing has its unit, shape and description
  (`unit deg · Position in right ascension.`). The rule is for every format:
  a structure's row has its one-line reading where the format declares one
  (`declaredLine` in `web/src/rowvalue.ts`).
- A column of arrays is shown a row at a time in the page panel. The Butler
  writes such a column as a list a row, and gives the dimensions of an array
  of two or more in `lsst::arrow::shape::<col>`, which is the chunk's `shape`
  field. `parquet_rows.rs` puts the rows back together from the repetition and
  definition levels, for any Parquet column of lists. The sample is
  `qubero-samples/parquet/butler_arrays.parquet`, written by
  `tools/make_butler_parquet.py arrays`. The Butler drops an astropy mask on
  an array column, and `compute_row_group_size` fails on a column of arrays of
  text, so neither can be in a file it wrote.
- A page of dictionary indices shows the values they stand for as well, read
  from the chunk's dictionary page.

**Not done.** The column values are in the page panel only. There is no table
of a Parquet file's rows across its columns.

## Raw camera files

One detector per file: an empty primary, 16 amplifier HDUs `Segment10` to
`Segment17` then `Segment07` to `Segment00`, each `RICE_1` with 576 × 2048
pixels, then empty `REB_COND` and `CONFIG_COND` tables. These read already.
The obs_lsst test copies are gzipped behind a `.fits` name and open through
the gzip template.

**The 64 MiB unpack cap.** A real raw is 16 × 576 × 2048 × 4 bytes, about
75 MB, past `codec::CAP_BYTES`. So a gzipped raw does not open
(`3018092000065-det000.fits`). The cap is a deliberate guard against zip
bombs. Decided 2026-10-21: leave the cap, and make large decoded spaces lazy
later (unpack only the part being viewed), as a project of its own.
