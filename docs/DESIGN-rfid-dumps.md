# Proxmark3 tag dumps: the JSON text, the tag's memory, and the links between them

Proposed design, not built. Written 2026-12-11 against commit 20d29336.

Research this builds on:

- `docs/rfid-proxmark-json.md` (the catalogue): every FileType the Proxmark3
  client (RRG/Iceman) writes or loads, with its members, block sizes and what
  the loader does with them.
- `docs/rfid-tag-layouts.md` (the layouts doc): what the bytes inside each
  tag family's memory mean.
- 37 sample files in `qubero-samples/rfid/`, not committed yet. Section B5
  lists them by family.

Licence: Qubero is MIT and Proxmark3 is GPL. Templates record format facts
(key names, block sizes, meanings) in our own words. They never copy
Proxmark3 code or large tables from it.

Claims about Qubero's code are marked **(read)** when they were read in the
code at 20d29336, and **(verify)** when the first build step must check them.

## What the user gets

Opening `hf-mf-4821B89C-dump.json`:

1. The file's tab shows the JSON text. Each hex string in it (`Card.UID`,
   each entry of `blocks`, each key in `SectorKeys`) has a reading: the bytes
   the digits stand for, with each pair of digits mapped to its byte.
2. A second tab, titled `hf-mf-4821B89C-dump.json › memory`, shows the tag's
   memory: the blocks joined in block-number order into one range of bytes,
   read with the tag's layout. For MIFARE Classic that is the manufacturer
   block, then the sectors, each ending in a sector trailer with its keys and
   access bits.
3. JSON values that repeat bytes of the memory (UID, SAK, ATQA, sector keys,
   access conditions) are linked to those bytes, and a mismatch is marked.
   JSON values that are not in the memory (an Ultralight signature, its
   counters, its GET_VERSION answer) are listed at the top of the memory tab
   and link back to the JSON.
4. The cursor can move between the two tabs: from a byte in the memory tab to
   its two hex digits in the JSON text, and from the digits to the byte.

These are the two transformation steps the owner asked to see: hex text to
bytes (the hex codec, one step per digit pair), and blocks to one memory
image (the join, one part per block).

```
hf-mf-4821B89C-dump.json            the file, space 0
  root: structure
    json                            JSON, with the family's schema
      Card.UID      "4821B89C"      reading: 4 bytes, hex codec
      blocks."0"    "4821B8..."     reading: 16 bytes, hex codec  --+
      blocks."1"    "86FB32..."     reading: 16 bytes, hex codec  --+  parts, each placed
      ...                                                           |  at its key x 16
      SectorKeys    ...             readings: keys, access bits     |
    memory                          joined stream  <----------------+
      the family's memory type      opens as "... › memory"
```

Out of scope: `.bin` and `.eml` dumps, MifareClassicTool's own text format,
and reading tags live. The memory layouts are built so that another app
can apply them to memory that never came from a JSON
file.

## A. IR additions

### A1. Hex codec

- New `Codec::Hex`, named `hex`, of kind `Encoding`, in its own file
  `codec/hex.rs`, next to the base64 decoder in `codec/mime.rs`.
- Two hex digits make one byte, high nibble first. Upper and lower case are
  both accepted.
- Spaces and tabs between digit pairs are skipped and traced as `Ignored`
  steps. The Proxmark3 loader also skips them (catalogue, "Hex strings").
- Any other character stops the decode with a refusal that names the
  character and its position. An odd number of digits is refused the same
  way. An empty string decodes to zero bytes.
- Each digit pair is one trace step of a new kind, `StepKind::Hex(u8)`, which
  holds the byte. Reusing `StepKind::Literal`, as quoted-printable does for
  `=E9`, was considered and rejected: the UI calls that step "literal", which
  reads as "taken as it is". A digit pair is an encoded byte, as a base64
  group is. The new kind costs one tag in the wasm interface and one string
  (`UNPACKED.stepName.hex`).
- MifareClassicTool writes `-` for nibbles it could not read, in its own
  format. This codec refuses them. A second codec, `Codec::HexOrDash`, reads
  them, and only the members of `blocks` use it (G18).
- Intel HEX and S-records are different formats with records of their own. If
  Qubero reads them later, they get their own codec names (`ihex`, `srec`).

### A2. JSON strings with a reading

The brief asked whether a JSON schema member should get a real `Ty`, or
whether templates should use `Step`s. A member gets a `Ty`. Steps are walks
that find the runs a join or a gather collects; they give nothing a type. The
listing, the inspector, wrong-value marks and connections all work on typed
nodes. The join in A3 still uses steps to reach the readings.

- `JsonSchema` gains `reading: Option<Ty>` **(read: today it has `type_name`,
  `members` and `rest`)**. It applies when the value is a JSON string, and
  says what the characters between the quotes are read as.
- The member's node stays `Ty::Json(Shape::Text, schema)`, so its row still
  shows the string. It gets exactly one child, the reading, placed over the
  string's content (after the opening quote and before the closing one), and
  has the member's name. The usual reading is a decoded run with the hex
  codec and the family's type inside. This follows `place_pickle_child`,
  which places a Latin-1 decoded run over a pickle string's bytes **(read)**.
- The reading must sit exactly over the digits. The join (A3) takes a part's
  position and size from the node it lands on, not from the member's
  `payload` **(read: `reach_part` uses the node's offset and `size_of`)**, and a
  member's own node covers its key, colon, value and comma **(read)**.
- Today a JSON text node is a leaf everywhere that asks `shape.composite()`.
  Those call sites need one helper instead, which says that a text node with
  a reading has one child. At 20d29336 they are `encode.rs:70`,
  `graph.rs:442`, `eval/mod.rs:1378, 1411, 1569`, `kinds.rs:190, 885`,
  `size.rs:514`, `shape.rs:330` and `listing.rs:331, 365` **(read)**, and
  possibly one in `memo.rs` near line 470 **(verify)**. A new `Shape` variant
  would let the compiler find them, but `Shape` describes the JSON value
  itself and is also used for editing (`scalar_literal`), so the helper is the
  smaller change.
- The string stays editable as text. Typing new digits changes the reading,
  and so the memory.
- Path rule R1: a path that reaches a JSON string with a reading continues
  into what the string is read as, through the decoded run to its contents,
  the way a path steps through an `At` today. `json.Card.SAK` then gives the
  SAK byte, not the text `"08"`. This check goes in `enter_at`, which is
  `#[inline(always)]`. It must stay a cheap test of the node's type, with the
  work in an `#[inline(never)]` helper (F1).
- A string without a reading is text, as now. `json.FileType` stays text, and
  `Ty::Match` can switch on it, as safetensors does on `dtype` **(read)**.
- The reading sees the raw characters, so JSON escapes are not undone. Hex
  digits never need escaping. A later base64 reading would, because `\/` is
  legal JSON, and would need an unescaping step first.
- `template_text.rs` prints the reading as part of the schema **(verify the
  spelling there)**.

### A3. Joining blocks by block number

What the join has to handle:

- `blocks` is an object keyed by decimal strings. Most writers emit keys in
  numeric order, but a tool that sorts keys as strings puts `"10"` before
  `"2"` (`f02pm3-4821B89C.json`).
- Blocks can be missing. `mct-UID_611AFB10-partial.json` has blocks 0 to 11
  and 16 to 63, because MifareClassicTool could not read sector 3.
- A block can be shorter than the family's block size (the last block of
  `legic v2` and `ndef` by design, any other block when damaged) or longer.
- Joining parts in file order would put block 10 where block 2 belongs in the
  f02pm3 file, and would move sectors 4 to 15 of the MCT file down by one
  sector. Both are wrong.

Additions:

1. `Ty::Stitched` gains `at: Option<Expr>`: where each part goes in the joined
   stream, evaluated once per part where the walk lands. It does for a join
   what `offset` does for `Ty::Gather` **(read)**. Without `at`, parts are
   joined end to end as now, so no existing template changes.
2. When `at` is given, `part_len` is the slot each part may fill. A part
   longer than its slot is cut to it: the extra bytes are left out of the
   stream, and the JSON member is marked (D4). A part shorter than its slot
   fills the start of the slot. If another part comes after it, the rest of
   the slot is a hole and the JSON member is marked. If it is the last part,
   the stream ends where its bytes end, with no hole and no mark. The last
   block of `legic v2` and `ndef` is short by design; in the other families,
   the layout shows the memory ending early, as it does for any file that
   ends early **(verify how a cut-off last field reads)**. To know a decoded part's
   length, the walk decodes it, which `measure_run` already does **(read)**;
   a hex block is 32 characters, so this costs almost nothing. Today a claimed
   length on a packed part is used as given **(read)**. With `at`, the part's
   length is the smaller of the claim and what the part decodes to.
3. Bytes that no part covers are a hole. A hole is a third `PartSource`, read
   through the existing path for unreadable bytes (`Source::unreadable`,
   `Unreadable { at, len, why }`), so the evaluator sees zeroes and the hex
   view shows `??` **(read)**. The blocks after a hole stay at the
   positions their block numbers give. A part whose reading refuses (not hex,
   an odd number of digits) is a hole too, with the refusal as its reason.
   Today a part that will not decode ends the stream **(read: `reach_part`
   returns `Reached::End` when `measure_run` fails)**; with `at`, the parts
   after it are still placed.
4. The stream's length is the larger of `len`, when the template gives one,
   and the end of the furthest part's bytes. A template that knows the card's size
   can give `len` and get a hole at the end for sectors missing there.
5. When two parts claim the same bytes (a key written twice, or both `"1"` and
   `"01"`), the first in file order is kept and the later one is marked on its
   JSON member. Which one the Proxmark3 loader keeps depends on how jansson
   treats duplicate keys **(verify)**. If it keeps the last, this rule should
   match it.
6. A key of `blocks` that is not a decimal number places no part, and its
   member is marked.
7. `Expr::JsonKey(n)`: the key of the nth JSON object member that encloses the
   frame, read as a whole number, where 0 is the nearest. For an array element
   it is the element's index. It fails when the key is not decimal. Its body
   goes in a cold function (F1). The join uses `JsonKey(0)` times the block
   size. `JsonKey(1)` has one known use: the reading of
   `SectorKeys.N.AccessConditions` needs N, because in sectors 32 to 39 of a
   4K card each data-block condition covers a group of five blocks (layouts
   doc, "16-block sectors"). The copy links (A4) need no key: they are
   declared on the memory side and find the JSON member by sector number
   through R2.
8. The walk has to go into JSON:
   - `Step::Each` fans out over the members of a JSON object or array, in file
     order. Today it requires `is_list`, which leaves out `Ty::Json`
     **(read)**.
   - `Step::Stream` looks into a JSON string's reading for the decoded run.
     Today `stream_under` looks through structures and `At` only **(read)**.
   - `Step::Field` already enters JSON members by key, through `child_index`
     **(read)**.
   - The MIFARE Classic join is then: from `json`, field `blocks`, each
     member, its stream; at `JsonKey(0)` times 16; each slot 16 bytes.
9. Where `at` is evaluated. Today `part_len` is evaluated one past the last
   field of the nearest structure above the landing (`part_holder`,
   `record_frame`) **(read)**. For a landing inside JSON, the nearest
   structure is the template's root, which knows nothing about the block. So
   `at`, and `part_len` when `at` is given, are evaluated with the landing
   itself as the frame, and `JsonKey(0)` climbs from the landing to the
   block's member.
10. What the web is told. For each joined stream, the core reports its holes,
    as offset ranges with their reasons, and, when every part had the same
    slot, the slot size. The web divides offsets by the slot size to get the
    block numbers in the template sentence and the loader note (D4). The
    family's `tag` and identifier fields give the rest of the sentence. This
    is new in the wasm interface **(verify what the joined-stream calls
    return today)**.

The Proxmark3 loader reads `blocks."0"` upward and stops at the first block
that is missing, empty or not hex. It pads a short MIFARE Classic block with
zeroes, and for other families it packs a short block tight, so later blocks
move down (catalogue, "What the loader requires"). Qubero places every block
by its number instead, because a hex editor shows the bytes the file has.
Where the two readings differ, the memory field has a note saying how much of
the file Proxmark3 would load (D4).

This may also close the HDF4 item under "Known gaps" in `DESIGN.md`, where a
missing table entry makes the values after it read too early: a hole would
keep them in place **(verify against that walk; not part of this work)**.

### A4. Connections between the JSON and the memory

Reading the JSON from inside the memory:

- The memory type sits inside the joined stream's space, but `find_field`
  climbs fields declared earlier out to the root whatever the space
  **(read)**. So each family's root is a structure that declares `json` first
  and `memory` after it, as safetensors declares `header` before the
  `tensors` that use it **(read)**. A root that is only a JSON type, as the
  Claude theme template's is, has no place for the join.
- With R1, memory types read JSON values through ordinary paths, such as
  `json.Card.Version.storage_size` or `json.Card.bytesperpage`.
- Path rule R2: a keyed lookup into a JSON object, picking the member whose
  key is a number written in decimal. `Elem` and `ElemWithin` stay
  positional **(read: `elem_path`, `elem_within_path`)**: changing them would
  break safetensors, which indexes its `header` object by position
  (`E::elem_field("header", E::idx(), ...)`) and whose keys are tensor names.
  So R2 is a new expression (or a path segment) that finds the member through
  `json_index`, which already looks members up by name. Positional `Elem`
  picks the wrong member when keys are sorted as strings, so the RFID
  templates use the keyed form.
- When a memory type uses a JSON value to choose its shape, the existing
  origins already record it, so the inspector's "Depends on" shows, for
  example, that the Ultralight layout's size came from `Card.Version` in the
  JSON. An origin whose source is in another space must display and be
  followable from the memory tab **(verify)**.

Copies:

- Much of the JSON repeats bytes that are in the memory: MIFARE Classic's
  `Card.UID`, and `SectorKeys.N.KeyA`, `KeyB` and `AccessConditions`. The
  catalogue says to link them to their bytes, not show them twice.
- A copy is not a validity rule. `s20-empty.json` has `Card.SAK` `09` while
  byte 5 of block 0 is `89`. NXP does not define SAK and ATQA as part of block
  0 at all; bytes 5 to 7 hold them by convention (layouts doc, "Manufacturer
  block"), and clone cards often disagree. A stale `SectorKeys` entry has no
  effect, because the loader ignores it. So a disagreement is shown in the
  muted tier of `DESIGN-wrong-values.md`, never in red.
- New `Field::same_as: Option<Expr>`: a path to a value that should equal this
  field's value. The relation has three results: same, differs, or could not
  compare (the path does not resolve, or one side does not read). It is not a
  `Valid` rule. It adds a role to origins, `copy`, so the inspector shows it as
  a link.
- It is declared on the memory side, for example `key_a` same as
  `json.SectorKeys[sector].KeyA`, because `find_field` only reaches fields
  declared earlier, and `json` is declared before `memory`. The JSON member
  gets the reverse link later, from an index built as the memory resolves.
  Until then the link shows from the memory side only.
- This is the declarative start of the roadmap item "Resilient redundant
  editing": two places that must agree, with the relation stated in the IR.

Values that are not in the memory:

- Some members describe the tag but have no bytes in its memory: Ultralight
  `Version`, `Signature`, counters and tearing flags; ISO 15693 `dsfid` and
  `afi`; Topaz `H0R1`; MIFARE Classic `ATS` (catalogue, "Members that are not
  in the memory").
- They are listed at the top of the memory tab in a group named `Card`, as
  zero-bit computed fields whose origins point at the JSON members (role
  `value`). Their inner structure (Version's vendor, product type and storage
  size) is declared once, on the reading in the JSON tab.

Memory types must also work without any JSON around them: the companion app
reads tags live, and `.bin` support may follow. A path to a field that does
not exist is an error, and `Expr::Or` does not catch it **(read: `Or`
evaluates its first operand with `?`)**. So each family builds its memory type
from a Rust parameter, with or without the dump. With the dump it has the
`same_as` links, the `Card` group and the variants chosen from JSON values.
Without it, the layout comes from the memory alone.

## B. Template structure

### B1. One template per family, chosen by the recogniser

The recogniser chooses the family from `FileType`, and each family is its own
template (`proxmark-mfc`, `proxmark-mfu`, and so on). Inside a family,
`Ty::Match` on `json.FileType` chooses between versions: `mfcard`, `mfc v2`
and `mfc v3`, or `15693` to `15693 v5`.

One template for all families, with a `Match` at its root, was rejected. The
JSON schema belongs to the `json` field, which must come before anything that
reads it, so a single template would need a single schema for every family.
Some keys mean different things in different families (`Card.Config`,
`Card.Blocks`), and one merged schema cannot give them types. Choosing a
schema from a member's value would be new IR, and it would do nothing that
choosing the template does not already do.

All the family names go to one builder function, which looks the family up in
a table. The camera raw formats already share a builder this way, each handed
the name it was found under **(read: `BUILTIN`)**.

### B2. The root

Every family's root is a structure with:

- `json`: the whole file as JSON, with the family's schema. Hex members have
  readings. Lenient parsing (C) is a flag on this schema.
- `memory`: the join (A3), read with the family's memory type. The `raw` forms
  (`raw`, and the old `14b`, `15693` and `legic`) hold the whole memory in one
  `raw` string, so their join has one part, the string's reading. That keeps
  the same field name, and the same tab title, for every family.

Exceptions:

- Families with no memory (`mfp`, `mfpkeys`, `mfdes`, `mfdes v2`,
  `fm11rf08s_nonces`) have no `memory` field. Their readings give the keys and
  nonces types.
- DESFire `mfdes v1` is a card image of applications and files, not one
  memory. Each file's `Data` string has a hex reading, which opens in a tab of
  its own as a decoded stream.

### B3. Card sizes and variants

- No family switches on an exact memory size. Partial dumps and unlisted
  variants would match no case.
- MIFARE Classic: sectors repeat until the memory ends, 4 blocks each up to
  sector 31 and 16 blocks each from sector 32. Mini, 1K, 2K and 4K all read
  with the one type, and so does a dump with more or fewer sectors than any
  of those sizes. The name (`MIFARE Classic 1K`) comes from the size
  and, when it is there, `Card.SAK`.
- Other families follow the same rule. The layout comes from what the memory
  holds, and the JSON refines it when present: `Card.Version` for Ultralight
  and NTAG, `Configuration` for iCLASS, `bytesperpage` for ISO 15693 v4 and v5.
- SAK and ATQA: the layouts doc says bytes 5 to 7 of block 0 are often SAK and
  ATQA, and the catalogue lists ATQA and SAK as not in the memory while also
  saying the writer takes them from block 0. Both are true. The card sends
  ATQA and SAK in answer to a select, and manufacturers usually also write
  them into block 0. So the Classic memory type calls bytes 5 to 7
  manufacturer data, and links them to `Card.SAK` and `Card.ATQA` only where
  the UID's length puts them: SAK at byte 5 and ATQA at 6 and 7 after a 4-byte
  UID and its BCC, SAK at 7 and ATQA at 8 and 9 after a 7-byte UID.

### B4. Files

`crates/core/src/formats/rfid/`:

- `mod.rs`: the table, with one row per FileType: its family, its block size,
  and whether it has a memory. Also the template names, for `BUILTIN` and for
  the shared builder. Written once, in the first build step, with every
  family in it.
- `proxmark.rs`: what all dumps share. The schema for the common members
  (`Created`, `FileType`, `Card`, `blocks`, `raw`), the recogniser, the
  builders for a hex reading and for the join (`blocks` at key times block
  size), and the generic template for an unknown FileType that has `blocks`,
  which takes its block size from the first block's length.
- One file per family. Each owns its memory type, its JSON schema, its `Card`
  group and its tag names: `mfc.rs`, `mfu.rs`, `iclass.rs`, `t55xx.rs`,
  `em4x05.rs` (also EM4x69), `em4x50.rs`, `iso15693.rs`, `st25tb.rs` (`14b`
  and `14b v2`), `hitag.rs` (all five Hitag FileTypes), `legic.rs`,
  `topaz.rs`, `lto.rs`, `cryptorf.rs`, `fudan.rs`, `ndef.rs`, `desfire.rs`,
  `mfp.rs`, `fm11rf08s.rs`.
- Readers that several families use get their own files. `ndef.rs` also
  exports the TLV and NDEF record types, which Ultralight (Type 2), MIFARE
  Classic NDEF sectors and ISO 15693 (Type 5) memories hold. `mad.rs` reads
  the MIFARE Application Directory in Classic sector 0.

The first build step creates every family file as a stub that returns the
generic template, and registers every template name in `BUILTIN` and in the
web's label table. After that, an agent adding a family edits only its family
file, its test file `crates/core/tests/rfid_<family>_real.rs` (one file per
format, as for the other formats), and its fixtures under
`crates/core/tests/fixtures/rfid/<family>/`. Agents working in parallel never
edit the same file.

What each family file provides:

- its memory type, built with or without the dump (A4);
- its JSON schema: readings for its hex members, types for its `Card` members;
- zero-bit fields that the web builds its sentence from (D4): `tag`, the tag's
  name such as `MIFARE Classic 1K` or `NTAG216`, and its identifier under one
  of three names the web knows: `uid`, `csn` or `serial`.

### B5. Families, FileTypes and samples

Block sizes are from the catalogue. Samples are file names in
`qubero-samples/rfid/`.

| Family file | FileTypes | Block bytes | Memory tab | Samples |
|---|---|---|---|---|
| `mfc.rs` | `mfcard`, `mfc v2`, `mfc v3` | 16 | yes | 17: `synthetic-mfcard-*` (1K with 4- and 7-byte UIDs, 2K, 4K, Mini), `synthetic-mfc-v2-1k-uid4`, `synthetic-mfc-v3-1k-uid4`, the `f02pm3-*` pair (one string-sorted), `mct-*` (one partial), `s20-empty` (Mini, SAK mismatch), `hotel-hf-mf-*` (`mfcard` without `Card`), `bambu-*-dump` |
| `fm11rf08s.rs` | `fm11rf08s_nonces`, `fm11rf08s_nonces_with_data` | 16 | only with data | `bambu-hf-mf-3A6C98F4-nonces_with_data` |
| `mfu.rs` | `mfu` | 4 | yes | `ntag216-empty`, `metro-taipei-*`, `offzone-badge-*` (CRLF line ends), `hf-mfu-04ECA16A7B1390-dump` (EV1), `niimbot-t15-30-210`, `metro-taichung-*-commented` (comments) |
| `iclass.rs` | `iclass` | 8 | yes | `hf-iclass-dump`, `hf-iclass-se-weird` |
| `st25tb.rs` | `14b`, `14b v2` | 4 | yes | `hf-14b-D0021F673CB26556-dump` (SRIX4K; key `"128"` is the system block, address 0xFF) |
| `iso15693.rs` | `15693`, `15693 v2` to `v5` | 4, 8, or `Card.bytesperpage` | yes | `hotel-hf-15-*` (two, FileType `15693`, one `raw` string) |
| `t55xx.rs` | `t55x7`, `t5555` | 4 | yes | `jantek-lf-t55xx-*` |
| `em4x05.rs` | `EM4205/EM4305`, `EM4469/EM4569` | 4 | yes | `kyber-s2-mace-windu` |
| `desfire.rs` | `mfdes`, `mfdes v1`, `mfdes v2` | none | no; files open as decoded streams | `hf-mfdes-ev1-*` (three card images, three key files) |
| `em4x50.rs`, `hitag.rs`, `legic.rs`, `topaz.rs`, `lto.rs`, `cryptorf.rs`, `fudan.rs`, `ndef.rs` | see the catalogue | 4 to 32 | yes | none: the dumps in the tests are made up, with facts from the data sheets |
| `mfp.rs` | `mfp`, `mfpkeys` | none | no | none |
| `proxmark.rs` | `raw` (`mem dump`, MAD), unknown FileTypes with `blocks` | one string, or the first block's length | yes | none |

The `fudan` writer at the catalogued commit builds its JSON from misread data
(catalogue, `fudan`), so that family marks the file's `Card` members and
`blocks` as unreliable rather than trusting them.

## C. Recognition

- One probe, run before the signature table and before `is_json`, next to the
  Claude theme probe, because the signature `{"` maps to `json`
  **(read: `recognise.rs`)**.
- When the whole file is inside the sniff window (`SNIFF_WINDOW`, 36,864 bytes
  **(read)**), the probe parses it. Otherwise it scans the window for the key
  and its value, as `is_claude_theme` does **(read)**. Writers put `Created`
  and `FileType` first, and the largest Classic sample is 17 KB, but ISO 15693
  and LTO dumps and `mem dump` raw files can be larger than the window.
- A file is a Proxmark3 dump when its root is an object with a string
  `FileType` that the table knows. Any `Created` value is accepted:
  MifareClassicTool and f02pm3 write their own (samples), and the loader never
  checks it.
- An unknown `FileType` is recognised as the generic template when the root
  also has a `blocks` object whose values are hex strings. That needs a parse,
  so it applies only to a file inside the window.
- Left to the plain JSON reader: FileType `settings` and `hid credential`;
  Proxmark3 JSON without a `FileType` (EMV, Calypso, FeliCa and FIDO output,
  and the client's bundled resource files); and JSON whose `FileType` is not
  in the table and that has no `blocks`.
- Lenient JSON. `metro-taichung-...-commented.json` has `//` comments after
  values. The strict parser rejects it, so today it is not even recognised as
  JSON **(read: `is_json` parses strictly)**. One parser with a lenient flag
  accepts `//` and `/* */` comments, following the rule "fast strict, slow
  lenient": try strict first. A comment belongs to the member whose extent it
  falls in, so a comment after a value stays with that value. At first only
  the Proxmark3 templates set the flag.
- In the web, `identity.ts` maps each template name to the `json` extension,
  as it does for `claudetheme` **(read)**.

## D. Web UI

### D1. Opening a dump

- The file-type line shows the family's sentence (D4).
- The memory tab's title comes from the lineage crumbs:
  `hf-mf-4821B89C-dump.json › memory` **(read: a tab whose lineage is known
  takes its title from it)**. Without crumbs, `JOINED.tabTitle` gives
  `memory joined from hf-mf-4821B89C-dump.json`.
- Recommendation: open the memory tab automatically when a dump is
  recognised, beside the file's tab, with the file's tab staying in front. The
  `Open joined stream` button stays on the `memory` row. Today a joined stream
  opens only from that button. (Open question 1.)

### D2. The JSON tab

- Listing, name and value first: `json` with its members in file order. A
  `Card` member shows its string and expands to its reading: the UID as bytes,
  SAK as a number. `blocks` has one row per block, closed on arrival when
  there are more than `LIST_OPEN_MAX` **(verify the constant)**. Each block
  expands to its reading.
- The `memory` row shows its size, `Open joined stream`, and the loader note
  when the file has a gap.
- The text column shows the JSON. Field shading follows the readings, so each
  digit pair of a block is one cell.
- Cursor: on a digit of a block string, the panel shows where that byte is in
  the memory (`0xC3 in the memory tab`). Clicking it shows the byte in the memory tab,
  opening the tab if needed. This is the reverse of the joined-stream rows the
  memory tab already has **(verify whether parts stored as they are already
  have it; parts read through a trace need it)**.

### D3. The memory tab

- Listing: the `Card` group first, then the family's layout (for MIFARE
  Classic: `manufacturer`, then the sectors, each with its data blocks and
  `trailer`).
- Field names use the datasheet's terms. Where the JSON has its own name for
  the same value (`KeyA`), the copy link shows that name.
- A hole shows as `??`, with the reason on hover. A field that lies wholly in
  a hole shows "missing from the file" as its value, in muted italic.
- Inspector, for a byte from a hex-decoded part: the existing rows under
  `JOINED.underCursor` say which block the byte came from
  (`0x3 in decoded blocks.12`) and where its two digits are in the file
  (`@0x1A2 in hf-mf-4821B89C-dump.json`) **(verify: the file row exists for
  stored parts; for parts read through a trace it needs a trace lookup)**. The
  step row names the step `hex digit pair`.
- Copies (A4) are rows of the inspector's properties, after `Position`,
  `Length` and the others. The strings are in G, item 21.
- With 16 bytes to a row, each MIFARE Classic block is one row and each row
  holds four Ultralight pages. A template hint for the row width would suit
  8-byte iCLASS blocks. It is not part of the first build.

### D4. Strings

All of these are proposals awaiting sign-off. They were drafted by the design
agent with the code in its context, so they should get a cold read by a fresh
agent before they ship (the `no-riddlespeak` skill's rule).

| Where | String | Note |
|---|---|---|
| Template label: picker, and the file-type line when there is no sentence | `Proxmark3 MIFARE Classic dump` | Pattern `Proxmark3 {family} dump`. Add `dump` to `NOUNS` in `filetype.ts`, or `templateTypeName` adds ` file` after it. |
| Other labels | `Proxmark3 Ultralight or NTAG dump`, `Proxmark3 iCLASS dump`, `Proxmark3 ISO 15693 dump`, `Proxmark3 ST25TB or SRx dump`, `Proxmark3 T55x7 dump`, `Proxmark3 EM4x05 or EM4x69 dump`, `Proxmark3 EM4x50 dump`, `Proxmark3 Hitag dump`, `Proxmark3 LEGIC Prime dump`, `Proxmark3 Topaz dump`, `Proxmark3 LTO cartridge memory dump`, `Proxmark3 CryptoRF dump`, `Proxmark3 Fudan dump`, `Proxmark3 raw dump`, `Proxmark3 dump` (generic) | |
| | `Proxmark3 NDEF message` | Add `message` to `NOUNS` too. |
| | `Proxmark3 MIFARE Plus keys`, `Proxmark3 DESFire dump or keys`, `Proxmark3 FM11RF08S nonces` | End in "s", so `templateTypeName` leaves them as they are. |
| File-type line (template sentence) | `MIFARE Classic 1K dump, UID 4821B89C` | `{tag} dump, {UID, CSN or serial number} {id}`, from the family's `tag` and identifier fields. |
| | `MIFARE Classic 1K dump, UID 611AFB10, 4 of 64 blocks missing` | Added when the memory has holes. |
| | `Proxmark3 dump, FileType "xyz", 32 blocks of 4 bytes` | Generic template. |
| Inspector, the row naming the decoder step | `hex digit pair` | `UNPACKED.stepName.hex`, beside `base64 group`. |
| Inspector, the heading over that row | `Decoded from` | Today `Unpacked from` for every codec. Use it for every codec of kind `Encoding`; base64 parts have the same problem today. |
| Hover over `??` bytes in the memory tab | `Missing from the file: 0xC0 to 0xFF` | Offsets in the memory tab, end included, in the user's hex digit style. |
| Mark on a line of the text column that has missing bytes | `missing from the file` | Beside `lineUnreadable` ("unpacking failed"). |
| Listing value of a field wholly in a hole | `missing from the file` | Muted italic. |
| Note on the `memory` row and at the top of the memory tab, when the file has a gap | `Proxmark3 loads only blocks 0 to 11 of this file. It stops at missing block 12.` | Muted. When block 0 is missing: `Proxmark3 cannot load this file: block 0 is missing.` |
| Mark on a block string that is too short | `Block too short: 10 of 16 bytes` | Red tier. Only when another block comes after it (A3, item 2). |
| Hover over `??` bytes from a block that would not decode | `Could not decode blocks.5`, then the codec's refusal on the next line, such as `Odd number of hex digits: 31` | |
| Mark on a block string that is too long | `Block too long: 18 bytes for a 16-byte block. The memory tab shows the first 16.` | Red tier. |
| Mark on the second of two blocks with one number | `Block 12 appears twice. The memory tab uses the first one.` | Red tier. Follow the loader if jansson keeps the last (A3, item 5). |
| Mark on a `blocks` key that is not a number | `Key is not a block number, so this entry is not in the memory tab.` | Muted: the loader ignores it too. |
| Mark on a string the hex codec refuses | `Not hex: "G" at character 5 of the string` | |
| | `Odd number of hex digits: 31` | |
| Inspector group for copies (`ROLE_GROUP.copy`). Not used, nor are the four rows after this one: G, item 21 has the strings that are. | `Copies` | Beside `Position`, `Length`, `Count`. The first draft, `Copy`, reads as the clipboard action. Another option, `Also stored at`, reads oddly over a row whose value differs. |
| Row in that group | `Card.SAK in the JSON` | Links to the member. |
| The same row when the values differ | `Card.SAK in the JSON differs: 09` | Muted mark. |
| The same row when they could not be compared | `Card.SAK in the JSON: couldn't compare (not hex)` | |
| Mark on a memory field whose copy differs | `JSON copy differs: Card.SAK is 09` | Muted tier. |
| Hover on the `Card` group in the memory tab | `From the JSON file. These values are not stored in the tag's memory.` | |
| Joined-stream rows for a hex-decoded part (`JOINED.at`, `JOINED.plusTitle`) | `0x3 in decoded blocks.12`, `Offset within decoded blocks.12` | Today `in unpacked`. Take the codec kind's words, as `UNPACKED.tabTitle` does. A part inside JSON is named by its JSON path. |
| Panel row in the JSON tab, cursor on a block's digits | `0xC3 in the memory tab` | `{offset} in the {stream field name} tab`. A click shows the byte in that tab. The first draft, `0xC3 in memory`, reads as RAM to a programmer. Another option: name the field `tag_memory`. |
| Hover on that row | `Show this byte in the memory tab` | |
| Mark on a `//` or `/* */` comment | `Comment: Proxmark3 cannot load a JSON file with comments` | Muted. Verify that jansson rejects comments before shipping. |

## E. Build order

### E1. First: MIFARE Classic, end to end

One agent, one branch, seven commits, each with its tests:

1. Hex codec: `Codec::Hex`, `StepKind::Hex`, the wasm tag, the step name.
   Tests: digit pairs, both cases, spaces and tabs, an odd count, a bad
   character, an empty string, the trace steps.
2. Readings: `JsonSchema.reading`, placing it over the string's content, the
   composite helper at every listed call site, R1, printing in
   `template_text.rs`. Tests: a small JSON template with a hex member, a path
   through the reading, an edit to the string.
3. The join: `Step::Each` and `Step::Stream` into JSON, `Stitched.at`, slots,
   holes, marked parts, `Expr::JsonKey`, R2. Tests on hand-made JSON:
   keys sorted as strings, a gap, a repeated key, a short block, a long block,
   a key that is not a number. Run `deep_questions`.
4. Copies: `Field::same_as`, the `copy` origin role, the muted mark, the
   inspector rows. Test: the SAK of `s20-empty`.
5. The `rfid` module: the table with every FileType, the stub family files,
   `proxmark.rs`, the recogniser, the lenient JSON flag, the generic template,
   the `BUILTIN` entries. Web: every template label, the sentence function, the
   loader note, and opening the memory tab if the owner agrees. Tests, in
   `crates/core/tests/rfid_recognise_real.rs`: every sample is recognised as
   its family; a `settings` file and JSON from other programs stay `json`.
6. The MIFARE Classic family: memory type, schema, copies, the `Card` group,
   tag names. Tests on every Classic sample (below), in
   `crates/core/tests/rfid_mfc_real.rs`.
7. A browser check with real samples, served and dropped onto the page: the
   JSON tab, the memory tab, the cursor in both directions, a hole, a
   mismatch.

What the Classic tests check:

- The `f02pm3` pair gives the same 1,024 memory bytes, though one file sorts
  its keys as strings.
- `mct-UID_611AFB10-partial`: 1,024 bytes; 0xC0 to 0xFF is a hole; sector 4
  starts at 0x100; the loader note names blocks 0 to 11.
- `s20-empty`: 320 bytes (Mini); the SAK copy differs (`09` in the JSON, `89`
  in block 0).
- `synthetic-mfcard-4k-uid4`: 4,096 bytes and 40 sectors, the last 8 with 16
  blocks each.
- `synthetic-mfcard-1k-uid7`: a 7-byte UID, with the SAK and ATQA links at
  bytes 7 to 9.
- `hotel-hf-mf-*`: written by an older client, with `blocks` before `Card`
  (checked: the members are `Created`, `FileType`, `blocks`, `Card`,
  `SectorKeys`). The copy links still resolve, since `json` is read whole
  before `memory`; SAK `0x88` is named.
- Every Classic sample reads with no refusals and no unexpected marks.
- `deep_questions` passes. The time to open the 4K sample in the browser is
  recorded (F3).

### E2. Then the families, in parallel

One agent per family file, in its own worktree. Each brief says:

- Merge `main` first. Edit only the family file, its test file and its
  fixtures (B4). Gate the merge on cargo's exit code, in a gate worktree away
  from the shared checkout.
- Leave the `KNOWN_FAILURES` list in `samples_real` alone. The stubs read
  every sample with the generic template, so committing the samples should
  add no failures there **(verify when the samples are committed)**.
- Record format facts in our own words, with the catalogue and the layouts
  doc as the sources. Copy no Proxmark3 code and no large tables.
- A family without samples uses fixtures made by hand from the catalogue's
  writer facts, and says so in the test.

Families with samples go first: `mfu`, `iclass`, `iso15693`, `st25tb`,
`t55xx`, `em4x05`, `desfire`, `fm11rf08s`. Then the rest.

PIT tags (ISO 11784/11785 FDX-B animal tags) are usually T5577 or EM4305
chips. Their 128-bit FDX-B telegram is in the data blocks. Reading it is a
step for the `t55xx` and `em4x05` agents after the block layout works
(layouts doc, sections 4, 7 and 8).

### E3. Later

- The reverse copy link, from a JSON member to its memory field. Built: see G,
  item 21.
- The MAD and NDEF readers shared across families. Built: see G, item 19.
- Each family's memory type registered as a template of its own for raw
  memory, if the owner agrees (open question 6).
- Holes in the HDF4 join.

## F. Risks

### F1. Evaluator frame depth

New expression arms that read bytes, and any `format!` in the recursive read
functions, go in their own `#[cold] #[inline(never)]` function returning
`R<T>`, or the depth tests overflow the stack.

- `Expr::JsonKey` is a new arm, so its body goes in such a function.
- R1 adds a test to `enter_at`, which is `#[inline(always)]`. The test must
  stay a match on the node's type, with any work in an `#[inline(never)]`
  helper.
- R2 changes `elem_path` and `elem_within_path`.
- `at` is evaluated by the join's walk, outside the recursive read frames.
- Run `cargo test -p qubero-core --test deep_questions` after every step that
  touches `eval/`.

### F2. Lazy evaluation

With `at`, the stream's length is known only after the walk has reached every
part, so asking the memory's size resolves every block: 256 members and 256
small decodes for a 4K card. The listing asks for the `memory` row's size when
the row appears. Joins over BAM and PDB files already walk every part this
way. Dumps have at most a few thousand parts; `mem dump` raw files are one
large part.

### F3. Performance

- `json_val` copies the subtree at every step of a path
  (`Arc::new(child.clone())`) **(read)**. Resolving each of n block members
  copies the whole `blocks` object, so the work grows with the square of the
  block count: 65,536 member copies for a 4K card's 256 blocks, and more with
  readings. Measure opening `synthetic-mfcard-4k-uid4.json` before and after
  step 3. If it shows, keep the parse tree's children behind `Arc` so that a
  step shares a child instead of copying it.
- Each reading that is opened is a small `Backing::Whole` space. The JSON tab
  opens a block's reading only when its row is expanded, and the join reads
  parts through the 16 MiB stitch cache **(read)**.
- No speed is claimed until it is measured.

### F4. Recognising JSON that is not a dump

Other programs' JSON may have a `FileType` member. Requiring a value from the
table, or a `blocks` object of hex strings, keeps them out. Test against the
JSON files elsewhere in `qubero-samples`.

### F5. Reading differently from the Proxmark3 loader

Qubero shows holes where the loader stops, and holes where the loader pads
with zeroes. The note on the memory field says what Proxmark3 would load. If
the owner prefers the loader's reading, the join can drop `at`, stop at the
first gap, and show the remaining blocks after it.

### F6. Facts not yet checked

How jansson treats duplicate keys and comments. Many facts in the layouts doc
are marked "not checked". Families should test against real samples wherever
they exist.

### F7. Gating

- `cargo test --release` runs past the 10-minute limit. Run
  `cargo test -p qubero-core -j 2` in the background.
- Export `QUBERO_SAMPLES` when two worktrees share a target directory, or the
  sample tests skip.
- Check each branch's diff for a committed `node_modules` symlink before
  merging.
- Commit the 37 samples to `qubero-samples` first, since the tests read them.

## Open questions for the owner

1. Should the memory tab open by itself when a dump is recognised? If so,
   should it open in front of the file's tab or behind it? Recommended: open
   it, behind the file's tab.
2. One template per family, about 20 names such as `proxmark-mfc`, with labels
   like `Proxmark3 MIFARE Classic dump`: is that acceptable?
3. When a JSON copy disagrees with the memory (SAK, keys): muted, as
   recommended, or red?
4. Sectors missing at the end of a dump: end the memory at the last block in
   the file (recommended), or extend it to the card's size, taken from
   `Card.SAK` or `Card.Version`, with a hole at the end?
5. Qubero places blocks by number and shows gaps as holes, where Proxmark3
   stops at the first gap. Keep Qubero's reading with the loader note
   (recommended), or follow the loader?
6. Should each family's memory layout also be a template of its own for raw
   memory (for the companion app and later `.bin` files), chosen by name and
   not recognised automatically? Recommended: yes.
7. Lenient JSON with comments: only for Proxmark3 dumps, or also for the plain
   `json` template?
8. May the 37 samples be committed to `qubero-samples`?
9. Sign-off on the strings in D4.

## G. Amendments after checking the code (2026-12-11, at 71be35e4)

A read-only pass checked every **(verify)** item. What changes:

1. **R2 is a new keyed lookup**, not a change to `Elem` (see A4): safetensors
   indexes its `header` object by position.
2. **Holes in a whole join are new work.** A small stream is joined whole
   (`lazy = len > whole_cap`, `stitch.rs:782`), and in that mode a part that
   fails or has the wrong length refuses the whole stream
   (`stitch.rs:885-886, 927-933`). Unreadable stretches exist only for streams
   read a part at a time (`SpaceSource::Joined`, `may_be_unreadable`). The join
   must: zero-fill gaps in `Made::Whole`; add a trace step that reads no input
   for each hole, since `check_tiles` needs the output tiled; keep a hole list
   for whole joins and make `may_be_unreadable` true there; sort parts by
   start, because `Stitch::part_at` (`space.rs:1414`) and the trace's
   `index_out` / `index_in` binary-search; take the length from the largest
   part end in `cut_parts` (`stitch.rs:1340`).
3. **The web shows one unreadable stretch per read** (`doc.ts:3809-3836`,
   `hexview.ts:1920`). A second hole on screen would show as `00`. `Doc.read`
   and the hex view must take a list of stretches.
4. **A fixed-size field past the end of its space fails its whole page**
   (`eval/mod.rs:2534, 2555`; `children_ready`, `mod.rs:1790`). Family layouts
   repeat to the end (`Until::End`), which drops a partial last element
   quietly, rather than declaring fixed sector counts.
5. **Readings in JSON: more call sites than `composite()`.** Also
   `place_child`'s JSON branch (`eval/mod.rs:1945`) must return a `Place` for
   the reading child (index 0 of a text node with a reading), as
   `place_pickle_child` does (`pickletree.rs:418, 548-565`); `json_val`
   (`jsontree.rs:44`), `json_child_count` (`jsontree.rs:106`), the child word
   (`mod.rs:1813`), size (`size.rs:355`) and `graph.rs:444`. A member's
   `payload` starts at the opening quote, so the reading starts one byte in
   and ends one byte before the end (`jsontree.rs:76-92`).
6. **template_text.rs**: `json_schema` (line 2299) prints the reading and must
   return `Result`; the type-order walkers (lines 551, 1475) must walk into
   readings.
7. **Cursor follow.** Joined tab to file already works for traced parts
   through `map_out` (the "Unpacked from" group, `inspector.ts:2428`) and the
   hex mark (`linkCursor`, `main.ts:169`), once the hex codec has a per-pair
   trace. File to joined tab marks bytes only when the tab is open; the
   inspector row in the file tab and opening the tab on click (D2) are new.
   `JOINED.at` says "in unpacked" for every packed part: use `codecWords(kind)`.
   A part reached by `Step::Each` is labelled `[j]` (`gather.rs:720`); a JSON
   member should be labelled by its key.
8. **Origins from another space show but cannot be clicked**
   (`Tab::origins`, `eval/tab.rs:253`, drops paths outside the tab). The
   `Card` group and copy links need an "elsewhere" target: the file path and a
   flag, followed in the web by focusing the file's tab.
9. **Blocks arrive open.** `arrivesOpen` (`flatten.ts:1224`) closes only
   `[n]` element names; JSON members keyed `"12"` are named fields. Extend it
   to members of a JSON object whose keys are all numbers.
10. **The tab label** drops the file crumb, so the memory tab shows `memory`;
    the title (hover, window) is `file.json › memory`.
11. **Opening the memory tab**: button only, no auto-open (answers open
    question 1 for now: a file inside a zip opens on demand).
12. **After the join step's review.** The slot of a block that will not
    decode counts toward the stream's length, the last block's included, so
    A3 item 3 holds over A3 item 4: a last block that is not hex ends the
    memory in a hole that says why. A stream over 64 MiB with a hole or a cut
    part is refused when opened as a tab, with its own message
    (`too-large-output`, `JOINED.tooLargeWithGaps`), until a joined read can
    leave gaps (item 2). A stray block number far past the rest is the usual
    cause. With no slot, an empty block or one that will not decode takes no
    room, and one inside another block's bytes is passed over.
13. **Classic sectors after the first review of the family.** The sectors
    repeat while a whole sector still fits (`Until::While`), up to 40, and
    the bytes after them are a `rest` field, absent when there are none.
    This replaces item 4's `Until::End` for Classic, and B3's "more sectors
    than any of those sizes": a block number is one byte, so no card has
    more than 40 sectors. Read to the end, a memory under 64 bytes failed
    outright, a sector the dump stopped part way through belonged to no
    field, and a stray block number such as `"10000000"` made 625,024
    sectors to walk (14.7 s in a debug build; 73 ms with the cap).
14. **Not built in the Classic slice, still to do.** E1 step 4 (copies) has
    been built since: see item 21. The zero-bit `uid` field and the web
    sentence and loader note (D4), which nothing in the web reads yet. The
    tag name from `Card.SAK` (B3), which needs the memory type built with
    and without the dump (A4), since an older `mfcard` file has no `Card`.
    The tests that wait on these: the hotel and `s20-empty` copy links, the
    loader note naming blocks 0 to 11 of `mct-UID_611AFB10-partial`, and the
    7-byte UID links at bytes 7 to 9. `Card.SAK` does name its value now
    (0x88 on the hotel cards), and `Card.ATQA` and `Card.SAK` of the wrong
    length are marked rather than failing. MifareClassicTool's `-` digits
    are read since item 18.
15. **After the review of the folded strings and the open buttons.** A
    template says which fields arrive shut (`Ty::shut`, `StructDef::shut`,
    `arrives_shut` in the node) and which root fields are offered wherever
    the cursor is (`Ty::open_anywhere`, `open_anywhere` on the root node).
    Only the Classic trailer's `nibbles` and the Proxmark3 `memory` use them;
    machinery in general, decoder traces included, arrives as it did before.
    The listing heading and the inspector both say `Open memory`. A JSON
    string read as hex takes only hex digits when edited, since its row shows
    the value and the string holds the digits. `Ty::hex_number` is for
    unsigned numbers only, and reads as `u8be hex` in the template text and
    `u8 hex` in the type column.
16. **The scaffold (E1 step 5).** Every FileType in the catalogue is in
    `KINDS`, with a `Memory` saying where its dump keeps the memory:
    `Blocks(n)`, `BlocksSizedByCard` (ISO 15693 `v4`, `v5`), `Raw`, or
    `None`. Every family file exists; all but `mfc.rs` are stubs that read
    the JSON with hex readings on `blocks` and `raw` only, and the memory as
    blocks of the family's size, up to 4,096, then `rest`. A family whose
    FileTypes keep the memory differently chooses by `json.FileType`
    (`Ty::Match`); `fm11rf08s_nonces` has an absent `memory`, and `mfp` and
    `desfire` have no `memory` field. One generic template, `proxmark`,
    serves the `raw` FileType and unknown FileTypes with hex `blocks`, so D4's
    `Proxmark3 raw dump` label is not used. Where the block size is not known
    ahead (the generic template, ISO 15693 `v4` and `v5` in the stub), each
    block is placed at its key times its own length (half its hex digits):
    the place of a block is worked out with the block as the frame, where no
    other JSON member can be named, so "the first block's length" (B5) is not
    reachable there. A family that can read its size at the `memory` field
    (`Card.bytesperpage`) can switch on it there and use fixed slots.
    Memory templates, `rfid-<family>-memory`, exist for every family with a
    memory except `fm11rf08s`, whose memory is a Classic 1K that
    `rfid-mfc-memory` reads. `rfid-ndef-memory` is an NDEF message or
    TLV blocks (item 19), labelled `NDEF message`. The family-file interface is in `formats/rfid/mod.rs`.
17. **The eight families with samples are built** (`mfu`, `iclass`,
    `iso15693`, `st25tb`, `t55xx`, `em4x05`, `desfire`, `fm11rf08s`; merged
    2026-12-11). Their reviews and a look in the browser left these open:
    - The overview rail and the listing still show a heading for a computed
      part that is absent or empty (`nfc` in an ISO 15693 memory). The hex
      view leaves it out, and shows the values of a computed part such as
      `emulation` under its heading.
    - A missing iCLASS block 6 or 10 failed `tag` and all or part of
      application 1. Fixed by item 18.
    - `field_doc`, `field_aside` and `field_valid` in `template.rs` ignore a
      name that is not a direct field. A debug assertion would catch it.
    - `em4x50`, `hitag`, `legic`, `topaz`, `lto`, `cryptorf`, `fudan` and
      `mfp` were stubs. They have layouts now, written from data sheets and
      other public documents. docs/rfid-tag-layouts.md says which of them were
      compared with a dump of a real tag.
    - Not checked against a real tag: FDX-B on an EM4305, 16- and 64-block
      ST25TB dumps, NTAG210 and NTAG212, and any T5555 dump.
18. **Dumps that are not whole.** Four changes, with their tests in
    `eval/tests/partial_dump.rs`:
    - Comments. `JsonSchema::with_comments` allows `//` and `/* */` in the
      JSON of the Proxmark3 templates, after the strict parser has refused
      it. A comment has no node. Its bytes are in the member it follows, up
      to the next key, or in the object when it follows the last member. D4's
      muted mark on a comment is not built.
    - `-` digits. A pair with a `-` in it is an unknown byte: a step of kind
      `HexUnknown`, and a hole of one byte whose reason is
      `unknown: the file has "-" in place of hex digits`. The holes are in
      `Part::unknown` for the joined memory and in `Backing::Whole::unknown`
      for the string's own reading, so the part keeps its length and its
      place, and unknown bytes next to each other are one hole. Any other
      character still refuses the whole block.
    - `Expr::Readable { at, len }` is 1 when the bytes are inside the space
      and none is in a hole. A layout that is chosen by bytes of the memory
      asks it, and falls back to plain bytes when they are not there. In an
      Ultralight dump without page 4, or with one of its first two bytes
      unknown, user memory is `data`, plain bytes. A later missing page where
      a TLV starts ends the list of TLVs there. `Readable` does not unpack
      compressed parts to answer: see its doc comment in `template.rs`.
    - A layout reads only the bits it decides by, with `PeekIn` at a bit
      offset, so that another unknown byte of the same word costs nothing.
      The T5577's basic or extended mode needs bytes 0 and 1 of block 0, and
      either one alone can rule extended mode out. When they do not settle it,
      `configuration` is 4 plain bytes, which keep their comparison with
      `Card.ConfigBlock`. Block 7 is `password` or `data` by the PWD bit,
      and plain bytes without it. An iCLASS block that starts an SIO needs its
      tag and length bytes only.
    - An `mfu` dump without `Card.Version` is read by the memory's size (item 21).
    - In the hex view, a field with bytes in a hole keeps its name and place,
      and its chip says how many bytes and why: `key_a 6 bytes unknown`,
      `[1] 1 of 16 bytes unknown`, `trailer 16 bytes missing`.
      The core gives it as `Span::unread`. Before, the chip was `unmapped`,
      with no name. Where a field or a list element cannot be placed, the
      rest of the structure or list it is in is one unmapped entry that says
      why, and the fields outside it are still named (`unplaced_gap` in `eval/listing.rs`).
    - The Listing has a row for such a field, with the same words in the value
      column (`6 bytes unknown`), and its siblings are read as usual. A field
      worked out from unreadable bytes says `depends on unknown bytes`. The
      fields before an unknown length are rows, and one `unmapped` row,
      `layout depends on unknown bytes`, covers the rest: a length, a type
      or the choice between two layouts is in those bytes. The size of the
      structure is then given as `up to 5 bytes`: the bytes left in what it is
      part of. At an offset in that row, the inspector shows the structure
      (`locate_placed`). `Evaluator::row` (`eval/unread.rs`) gives these rows, with `NodeInfo::unread` set and
      `Value::Unread`. `Evaluator::node` still fails for a field in a hole,
      because template expressions and checks rely on that. A child
      that cannot be placed comes back from `children_ready` as an error with
      the children before it, which the wasm reply carries as `ready`.
    - A table cell for such a field is drawn as `??`. Copied rows and CSV or
      TSV exports leave it empty, and a JSON export has `null`.
    - The Report of the memory lists the bytes as a finding for each reason,
      `4 of 48 bytes missing from the file` or `1 of 48 bytes marked unknown in
      the file`. The Report of the dump file has the same finding, as `4 of 48
      bytes in memory missing from the file`. A field that cannot be read for them is not counted as a
      length that does not match its part.
    - In the JSON, a block with `-` digits is one row like its neighbours:
      `?? ?? ff 07`, followed by `2 of 4 bytes unknown`. Its edit box has the
      digits as they are in the file.
19. **NDEF and the MAD.** `ndef.rs` has the TLV blocks and NDEF records that
    `mfu.rs`, `iso15693.rs`, `mad.rs` and the `ndef` FileType read. `mad.rs`
    adds four fields to the end of the Classic memory, all of them absent on
    a card without a MAD:
    - `mad` and `mad_sector_16`, the two parts of the directory. Sector 0's
      general purpose byte says whether there is a MAD. A part that is all
      0x00 or all 0xFF is taken as never written. Nothing else in the
      directory makes it absent: a wrong CRC or publisher sector is marked.
    - `ndef`, the data blocks of the NDEF sectors joined with `Ty::Stitched`
      and read as TLV blocks. NDEF sectors are contiguous, so an NDEF sector
      that comes right after one with no AID in the dump is not joined, and
      neither are the NDEF sectors after it: part of the message may be in
      the sector between.
    - `ndef_may_be_incomplete`, which says what is missing that may be part of
      the NDEF data: the AIDs of some sectors, or NDEF sectors that are past
      the end of the dump. Absent when neither is missing.

    Without block 3 there is no telling whether a card has a MAD, and all four
    are absent. A version 2 card whose sector 16 was never written does
    not have `ndef_may_be_incomplete`, although its NDEF data may go on past sector 15.

    Not read: the general purpose byte of an NDEF sector, the card holder
    sector (AID 0x0004), a payload split across chunked records, and UTF-16
    text, which stays bytes.
20. **Declared checks have no effect in a joined or unpacked stream.** A check
    declared with `Ty::field_check` works only on a field in space 0, the
    file's own bytes. `coverage` in `eval/check.rs` returns no check when
    `self.memo.get(path).is_none_or(|r| r.space != 0)`. `check_of`,
    `run_check` and `eager_check` all ask `coverage` first, so such a field
    has no mark in the listing and no result in the inspector. The memory of a
    Proxmark3 dump is a joined stream, also when it is open in its own tab,
    because the tab reads its fields in the file's reading (`eval/tab.rs`). So
    the two MAD CRCs (`Checksum::Crc8Mad`) are checked in a file opened with
    `rfid-mfc-memory`, and not in a dump. A stream whose tab has a template
    chosen from its bytes is a reading of its own, in space 0, and its checks
    work.

    `eager_check` is what marks a wrong checksum without being asked. It sums
    only a run of the file of at most 64 KiB (`EAGER_CHECK_BYTES`) whose bytes
    have already arrived, and never unpacks anything. Both MAD parts are well
    under that limit, so the space is the only thing in the way. Changing it
    affects every format that declares a check on a field inside a stream, so
    it needs a change of its own, tested on the whole sample collection.
    `run_in_file` and `field_run` assume space 0 too. `field_valid` does work
    in a stream, so `publisher_sector` is marked in a dump.
21. **Copies (A4, E1 step 4).** `Field::same_as` names the field that repeats a
    field's bytes, and `eval/copies.rs` compares the two.

    How it differs from A4:
    - `SameAs` holds the expression that names the other field (`Ref`, `Within`
      or `JsonMember`) and, when a field is only some of the other's bytes,
      which ones. The Ultralight UID is in two pieces, and `AccessConditions`
      covers both the access bits and the user byte.
    - Bytes are compared, not values. Several of the fields are structures, or
      bytes with no single value.
    - There is no `copy` origin role. `Evaluator::copies` is a question of its
      own. Origins are what decided a field, and the arrows, the chips' corner
      marks, the diagram pieces and the report all draw them that way; every one
      of them would have had to leave copies out.
    - The difference is in `NodeInfo::copy_differs` and `Span::copy_differs`, not
      in `problem`, so it is in no count of wrong or unrecognised values. A
      structure has no chip in the hex view, so the fields in it whose bits
      differ have the mark there.
    - `SameAs::usually_set` says which bits a field often has set when the copy
      does not, with a sentence that says so. A difference in those bits alone,
      in that direction, is not marked. The inspector shows it as a `usual
      difference`, with the sentence.
    - `SameAs::unless_empty` names another field that is empty when the copy is
      only a placeholder, with a sentence. The two are then not compared.

    The results. Same and differs are as A4 has them. Could not compare is for a
    member that is there and is empty, not a string, not hex, or the wrong
    length, and for memory bytes in a hole. `copies` still gives the JSON's value
    for a field in a hole, and the inspector shows it under the field's row. A
    member or a whole `SectorKeys` that is absent gives nothing.

    The reverse link is built. Asked about a JSON value, `copies` reads the
    structures that declare a copy, and the lists they are in, and keeps an
    index of what each JSON value is repeated in until the next edit. On a
    4K dump that is 40 sectors. Only the inspector asks.

    Where the bytes are copied:

    | Family | `Card` or `SectorKeys` member | Field of the memory |
    |---|---|---|
    | MIFARE Classic | `Card.UID`, `SAK`, `ATQA` | `uid`, `sak`, `atqa` of block 0, with a 4-byte or a 7-byte UID |
    | | `SectorKeys.N.KeyA`, `KeyB` | `key_a`, `key_b` of sector N's trailer |
    | | `SectorKeys.N.AccessConditions` | `access_bits` (bytes 1 to 3) and `user_byte` (byte 4) |
    | Ultralight, NTAG | `Card.UID` | `uid_0_2` and `uid_3_6` |
    | iCLASS | `CSN`, `Configuration`, `Epurse`, `Kd`, `Kc`, `AIA` | the header's field of the same name |
    | EM4x05 | `UID`, `Config`, `Protection1`, `Protection2` | `uid`, `config`, `protection_1`, `protection_2` |
    | EM4x69 | `UID`, `Config`, `Protection` | `uid`, `config`, `protection` |
    | T55xx | `ConfigBlock` | `configuration` |
    | EM4x50 | `Protection`, `Config`, `Serial`, `UID` | `protection`, `control`, `serial`, `device_id` |
    | Hitag 1 | `UID` | `uid` |
    | Hitag 2, Hitag S | `UID`, `Config` | `uid`, `configuration` |
    | Hitag, old FileType `hitag` | `UID` | the first 4 bytes: `uid`, or `block_0` on a Hitag µ |

    ATQA is in the same byte order in both places in every sample with a `Card`
    (`mfcard` and `mfc v2` from Proxmark3 and other tools; `mfc v3` only in a
    synthetic file), so it is compared as it is written.

    Every copy in the public samples agrees but one, `Card.SAK` in
    `s20-empty.json`, which differs in the usual way (below).
    `tests/rfid_copies_real.rs` has the numbers.

    The stored SAK. Many cards have 0x80 set in block 0's SAK byte and answer a
    select without it. NXP does not document this: MF1S50YYX, MF1S70YYX and
    AN10833 give the answered SAKs, 08 and 18, and call the stored byte
    manufacturer data. The Proxmark3 project's `magic_cards_notes.md` says it of
    some cards, and the NXP cards its client tells apart by block 0 have the
    pairs 08 and 88, and 09 and 89. Fudan's FM11RF08 stores 08. Infineon's
    SLE66R35 answers with 88 and stores 88. The reverse, 88 in `Card` and 08
    stored, has no such source and is marked. For cards with a 7-byte UID the
    same notes say it with a question mark; it is taken as usual for them too.

    Block 0 with any of its first 9 bytes missing or unknown does not say how
    long the UID is. The length of `Card.UID` then decides between the layouts
    for a 4-byte and a 7-byte UID (`Expr::BytesIn`, which is 0 for a member that
    is not there or is not hex), and without one it is read as a 4-byte UID. In
    the other families a field that is copied keeps its place when its bytes are
    missing. An
    Ultralight dump with no `Card.Version` used to lose its tag and its
    configuration pages; it is now read by its size.

    Not declared:
    - LEGIC and Topaz have `Card` members that may repeat memory bytes, and no
      memory layout yet, so there is no field to declare it on.
    - A `hitagu` dump's `Card.UID` and `Card.ICR` are not in its blocks.
    - ISO 15693, ST25TB, DESFire and MIFARE Plus dumps repeat nothing.
    - An Ultralight's `Card.Version` and `Signature` are not in its memory.

    When Proxmark3 cannot work out a card's UID it writes an empty `UID`, `SAK`
    `00` and `ATQA` `0000`. None of the three is then compared.

    A value is written as the field the reader is on writes its own: `0x0004`
    for the ATQA, which is shown as a little-endian number, and `04 00` beside a
    run of bytes.

    The strings, in `PROPERTIES.copy` and `eval/copies.rs`. `Copies` was already
    the label for what an LZ77 match copies:

    | Where | String |
    |---|---|
    | Inspector, on a field of the memory | `In the JSON   0x18 · differs`, then the link `Card.SAK` |
    | | `In the JSON   0x0004 · same`, then `Card.ATQA` |
    | | `In the JSON   0x69 · same`, then `SectorKeys.3.AccessConditions, byte 4 of 4` |
    | Inspector, on a field inside a structure that differs | `In the JSON   ff 07 81 · differs from ff 07 80 here`, under the structure's name |
    | Inspector, on a JSON value | `In tag memory   0x08 · differs`, then `sectors[0].manufacturer.sak` |
    | | `In tag memory   ff 07 80 · same as decoded bytes 1 to 3 of this string` |
    | | `In tag memory   69 · differs: decoded byte 4 of this string is 70` |
    | A usual difference, from either side | `In the JSON   0x09 · usual difference`, the link, then `Many NXP cards store the SAK in memory with 0x80 added, and answer readers without it.` |
    | Not compared | `In the JSON   not compared`, then `Card.UID is empty`, with `Card.UID` the link |
    | Not compared, bytes in a hole | `In the JSON   a0 a1 a2 a3 a4 a5 · not compared`, the link, then `key_a is missing from the file` |
    | | The same, with `key_a is unknown` |
    | | The same, with `1 of 4 bytes of uid is unknown` |
    | Not compared, a placeholder | `In the JSON   0x00 · not compared`, the link, then `When Card.UID is empty, Proxmark3 saves SAK 00 and ATQA 0000 as placeholders.` |
    | Hover on the mark | `sak is 0x08 here, but 0x18 in the JSON (Card.SAK)` |
    | | `access_bits is ff 07 80 here, but ff 07 81 in the JSON (SectorKeys.1.AccessConditions, bytes 1 to 3 of 4)`, on each part of it that differs |
    | Hover on the link | `Go to Card.SAK in the s20-empty.json tab` |
