# Proxmark3 (RRG/Iceman) JSON dump format

Facts about the JSON files the Proxmark3 RRG client writes and reads, collected
so Qubero can recognise them and show the tag memory as its own tab. Proxmark3
is GPL; this file records format facts only (key names, sizes, meanings), no
code.

Source: `RfidResearchGroup/proxmark3`, default branch `master` at commit
`a40cdad2366459a15dcbd8e6505ac9805b2823b6` (read 2026-12-11). Older behaviour
was checked against `client/src/fileutils.c` at tags v4.13441, v4.16191,
v4.17140, v4.17511, v4.17768, v4.18218, v4.18994, v4.20728 and v4.23346.

Main functions, all in `client/src/fileutils.c`:

- `prepareJSON` writes every dump type (called by `saveFileJSON`, `saveFileJSONex`, `sprintJSON`).
- `loadFileJSONex` reads every dump type (called by `loadFileJSON` and `pm3_load_dump`).
- `pm3_save_dump`, `pm3_save_dump_cb`, `pm3_save_dump_json`, `pm3_save_mf_dump`, `pm3_save_fm11rf08s_nonces` are the wrappers the commands call.
- Hex helpers live in `client/src/emv/emvjson.c` (`JsonSaveBufAsHexCompact`, `JsonLoadBufAsHex`, `JsonSaveStr`) and `client/src/util.c` (`sprint_hex_inrow`, `param_gethex_to_eol`).

## The envelope

Every dump file is one JSON object, written with 2-space indent, keys in the
order they were first set:

| Member | Type | Meaning |
|---|---|---|
| `Created` | string | Always `"proxmark3"` from `prepareJSON`. `tools/dfc_converter.py` writes `"proxmark3 dfc_converter"`. The loader never reads it. |
| `FileType` | string | Selects the layout. The loader's only discriminator. |
| `Card` | object | Card identity and per-tag metadata. Members differ per type. |
| `blocks` | object | Tag memory. Keys are decimal block numbers as strings (`"0"`, `"1"`, ... no leading zeros, not an array). Values are hex strings. |
| others | | `SectorKeys`, `Applications`, `raw`, `nt`, `Version`, etc., per type. |

Order in real files: `Created`, `FileType`, `Card`, `blocks`, then
`SectorKeys` (MIFARE Classic). The writer creates `SectorKeys` after
`blocks."3"`, so it always follows `blocks`.

### Hex values

- Written by `JsonSaveBufAsHexCompact`: uppercase, two digits per byte, no separators (`"1D357AE9"`).
- A zero-length value is written as `""`.
- The loader (`JsonLoadBufAsHex` via `param_gethex_to_eol`) accepts upper or lower case and skips spaces and tabs inside the string. Any other character, an odd digit count, or more bytes than the destination fails that one value.
- The writer formats through a fixed 16 KiB text buffer. The DESFire writer's own comment says long values get truncated, and it uses a separate routine for file contents. Do not assume a long `raw` string is complete.

### Key paths

Writers use paths such as `$.Card.UID` and `$.blocks.12`. A path starting with
`$` creates nested objects. A key passed without `$` is set literally on the
root, dots included: `"Ndef.Size"` (NDEF) and `"show.emoji"` (settings) are
single top-level keys with a dot in the name.

### What the loader requires

- Root must be an object. `$.FileType` must be a string, at most 99 characters.
- Lookup is by path, so key order does not matter.
- `blocks` is read from `"0"` upward and stops at the first block that is missing, not a string, empty or unparseable. Gaps end the memory.
- A short block logs a warning. MIFARE Classic (`mfcard`, `mfc v2`, `mfc v3`) zero-pads it to 16 bytes. Every other type advances by the bytes actually read, so later blocks shift down.
- `Card` members are ignored by most readers; see each type.
- An unknown `FileType` fails with "unsupported FileType". `settings` returns success with no data.

## FileType catalogue

Summary. "Writer" says whether a command at this commit still emits it.
"bin = blocks" says whether the companion `.bin` written beside the JSON is
the same bytes as the concatenated `blocks`.

| FileType | Tag family | Block bytes | Writer at HEAD | Loader | bin = blocks |
|---|---|---|---|---|---|
| `raw` | any (flash memory, MAD) | n/a, one `raw` string | yes | yes | yes |
| `mfcard` | MIFARE Classic | 16 | no (old) | yes | yes |
| `mfc v2` | MIFARE Classic | 16 | yes | yes | yes |
| `mfc v3` | MIFARE Classic EV1 | 16 | case exists, no caller | yes | n/a |
| `fudan` | Fudan FM11RF005SH / 08 | 4 | yes, but broken (see below) | yes | `.bin` yes; JSON unreliable |
| `mfu` | Ultralight / NTAG | 4 | yes | yes | no, `.bin` has a 56-byte header |
| `hitag` | Hitag (unspecified) | 4 | no (old) | yes, read as Hitag 2 | yes |
| `hitag1` | Hitag 1 | 4 | case exists, no caller | yes | n/a |
| `hitag2` | Hitag 2 | 4 | yes | yes | yes |
| `hitags` | Hitag S | 4 | yes | yes | yes |
| `hitagu` | Hitag µ | 4 | yes | yes | yes |
| `iclass` | iCLASS / PicoPass | 8 | yes | yes | yes |
| `t55x7` | T5577 / T55x7 | 4 | yes | yes | yes |
| `t5555` | T5555 | 4 | case exists, no caller | no | n/a |
| `14b` | ISO 14443-B | n/a, `raw` | no (old) | no | |
| `14b v2` | ISO 14443-B, SRx/ST25TB, Xerox | 4 | yes | yes | yes |
| `15693` | ISO 15693 | n/a, `raw` | no (old) | yes | |
| `15693 v2` | ISO 15693, 4-byte blocks | 4 | no (old) | yes | |
| `15693 v3` | ISO 15693, 8-byte blocks | 8 | no (old) | yes | |
| `15693 v4` | ISO 15693 | from `Card.bytesperpage` | case exists, no caller | yes | |
| `15693 v5` | ISO 15693 | from `Card.bytesperpage` | yes | yes | JSON only, no `.bin` |
| `legic` | LEGIC Prime | n/a, `raw` | no (old) | yes | |
| `legic v2` | LEGIC Prime | 16, last may be short | yes | yes | yes |
| `EM4205/EM4305` | EM4x05 | 4 | yes | yes | yes |
| `EM4469/EM4569` | EM4x69 | 4 | yes | yes | yes |
| `EM4X50` | EM4x50 | 4 | yes | yes | yes |
| `topaz` | Topaz / Jewel (NFC Type 1) | 8 | yes | yes | yes at HEAD; no in releases to v4.23346 |
| `lto` | LTO cartridge memory | 32 | yes | yes | yes |
| `cryptorf` | CryptoRF | 8 | yes | yes | yes |
| `ndef` | NDEF message or TLV blocks from any tag | 16, last may be short | yes | yes | yes |
| `mfp` | MIFARE Plus keys | none | no (old) | no | |
| `mfpkeys` | MIFARE Plus keys | none | yes | yes | key file only |
| `mfdes` | DESFire keys (old) | none | case exists, no caller | partial | key file only |
| `mfdes v2` | DESFire keys per application | none | yes | yes | key file only |
| `mfdes v1` | DESFire card image | none, per-file `Data` | yes | yes | JSON only |
| `fm11rf08s_nonces` | FM11RF08S nonce capture | none | yes | no (Python script reads it) | |
| `fm11rf08s_nonces_with_data` | same, plus 1K memory | 16 | yes | no | |
| `settings` | client preferences | none | yes | yes, no data | |
| `hid credential` | HID SAM credential | none | yes | own reader | |

### `raw`

- Writer: `prepareJSON` case `jsfRaw`. Callers: `cmdflashmem.c` (`mem dump`), `cmdmad.c`.
- Members: `raw` (top-level hex string, whole buffer). No `Card`, no `blocks`.
- Loader: reads `$.raw` up to the caller's buffer size.

### MIFARE Classic: `mfc v2` (current), `mfcard` (old)

- Writer: `prepareJSON` case `jsfMfc_v2`, always reached through `pm3_save_mf_dump`. Callers: `hf mf dump`, `hf mf autopwn`, `hf mf esave`, `hf mf csave`, `hf mf gsave`, `hf mfp dump`, and `fm11_save_recovery_outputs` in `cmdhfmfsen.c`. Every one passes `jsfCardMemory`, but `pm3_save_mf_dump` ignores that argument and always writes `mfc v2`. `mfcard` was the name of the same layout up to about v4.16191 (`jsfCardMemory`), and current `prepareJSON` writes nothing for `jsfCardMemory`.
- Block size 16. Block counts: Mini 20 (5 sectors), 1K 64 (16), 2K 128 (32), 4K 256 (40). Sectors 0 to 31 have 4 blocks; sectors 32 to 39 have 16 blocks. A 1K EV1 constant of 72 blocks (sectors 16 and 17 extra) exists in `mifaredefault.h`.
- `Card.UID`, `Card.ATQA` (2 bytes), `Card.SAK` (1 byte): `pm3_save_mf_dump` derives them from block 0.
  - 4-byte UID when byte 4 equals the XOR of bytes 0 to 3 (BCC) and the top two bits of byte 6 are clear: UID = bytes 0 to 3, SAK = byte 5, ATQA = bytes 6 to 7 in stored order.
  - Otherwise, 7-byte UID when the top two bits of byte 8 are `01`: UID = bytes 0 to 6, SAK = byte 7, ATQA = bytes 8 to 9.
  - Otherwise `UID` is `""`, `ATQA` `"0000"`, `SAK` `"00"`, and a warning is printed.
  - Older files do not always match block 0. The repo sample `traces/mifare/s20-empty.json` (`mfcard`) has `SAK` `09` while block 0 byte 5 is `89`. Show `Card` as the file's claim, not as a decoding of block 0.
- `blocks."N"`: 16 bytes each.
- `SectorKeys."S"` is written for every sector trailer, keyed by sector number. Every member duplicates trailer bytes:
  - `KeyA`: trailer bytes 0 to 5.
  - `KeyB`: trailer bytes 10 to 15.
  - `AccessConditions`: trailer bytes 6 to 9, so 3 access bytes plus the general-purpose (user) byte.
  - `AccessConditionsText."blockN"`: four English strings, one per access group, keyed by absolute block number. The keys use the trailer number minus 3, minus 2, minus 1 and the trailer itself, even in 16-block sectors where each group covers 5 blocks.
  - `AccessConditionsText.UserData`: trailer byte 9 again, as hex.
- Loader: reads only `blocks`, from 0 until a block is missing or the buffer (4K) is full. `Card` and `SectorKeys` are ignored, so editing them changes nothing on reload.

### `mfc v3`

- Writer: `prepareJSON` case `jsfMfc_v3`; no command calls it at this commit.
- Same `blocks` and `SectorKeys` as `mfc v2`. `Card` has `UID`, `ATQA`, `SAK`, `ATS`, and `SIGNATURE` (32 bytes, key spelled in capitals).
- `Card.ATS` is written with a length of 1 byte, so only the first ATS byte appears.
- Loader: reads `Card` members, then `blocks` as for `mfc v2`.

### `fudan`

- Writer: `prepareJSON` case `jsfFudan`. Caller: `CmdHFFudanDump` in `cmdhffudan.c` (`hf fudan dump`).
- The writer case expects a card-info record (UID, ATQA, SAK, ATS) followed by a length and a pointer to the memory, the same record MIFARE Classic uses. The dump command passes the raw memory bytes instead. At this commit the JSON `Card` members and `blocks` are therefore built from misread data and should not be trusted. The `.bin` written beside it is the raw memory.
- Intended layout: `Card.UID`, `Card.ATQA`, `Card.SAK`, then `blocks` of 4 bytes each.
- Memory size in the dump command: 64 blocks (256 bytes) for FM11RF008M, 8 blocks (32 bytes) for every other type.
- Loader: blocks only, so a hand-made or older file with correct `blocks` still loads.

### `mfu` (MIFARE Ultralight, NTAG)

- Writer: `prepareJSON` case `jsfMfuMemory`. Callers: `CmdHF14AMfUDump` and `CmdHF14AMfuESave` in `cmdhfmfu.c`.
- The input is the 56-byte header of the `.bin` followed by pages. Header order: version 8, TBO 2, TBO1 1, page count 1, signature 32, three counter+tearing slots of 4 bytes.
- `Card` members:
  - `UID`: 7 bytes derived from the blocks: block 0 bytes 0 to 2, then block 1 bytes 0 to 3. The BCC bytes (block 0 byte 3, block 2 byte 0) are skipped.
  - `Version`: 8 bytes, the GET_VERSION response.
  - `TBO_0`: 2 bytes. `TBO_1`: 1 byte.
  - `Signature`: 32 bytes, the READ_SIG response.
  - `Counter0`, `Counter1`, `Counter2`: 3 bytes each. `Tearing0`, `Tearing1`, `Tearing2`: 1 byte each. (Datasheet knowledge, not from the source: Ultralight EV1 has three counters; NTAG21x has one NFC counter, read as counter 2.)
  - The header's page-count byte is not written.
- `blocks`: 4-byte pages, as many as the dump holds. Datasheet page counts (not from the source): Ultralight 16, Ultralight C 48, Ultralight EV1 20 or 41, NTAG210 20, NTAG212 41, NTAG213 45, NTAG215 135, NTAG216 231.
- The repo note `doc/mfu_binary_format_notes.md` says that when the password and PACK are known, the client writes them into their normal page positions. The memory is then not an exact readout, since those pages read as zero from a real tag.
- Loader: reads `Version`, `TBO_0`, `TBO_1`, `Signature`, `CounterN`, `TearingN` into the header, then up to 256 pages, and sets the page count to the number of pages minus 1. `Card.UID` is ignored.
- Older binary prefix (48 bytes) and the plain prefix-less form exist only as `.bin`.

### Hitag: `hitag` (old), `hitag1`, `hitag2`, `hitags`, `hitagu`

All use 4-byte blocks. Writer: `prepareJSON` cases `jsfHitag1`, `jsfHitag2`, `jsfHitagS`, `jsfHitagU`.

- `hitag2`: caller `cmdlfhitag.c` (`lf hitag dump`) always saves 32 bytes (8 blocks).
  - `Card.UID`: block 0 (4 bytes).
  - `Card.Config`: block 3 (4 bytes), written when at least 16 bytes.
  - `Card.Blocks`: integer block count.
  - Blocks 1 and 2 hold the password or crypto key, and block 3 starts with the configuration byte (layouts doc, section 10). When the tag does not answer for block 1 or 2 in crypto mode, the firmware fills it from the key the user gave, and any other block with zeros. The file does not mark this.
- `hitag1`: same members as `hitag2` without `Config`. No command emits it at this commit; `HITAG1_MAX_BYTE_SIZE` in `include/hitag.h` is 64 bytes.
- `hitags`: caller `cmdlfhitaghts.c` (`lf hitag hts dump`).
  - `Card.UID`: page 0. `Card.Config`: page 1. `Card.Blocks`: integer.
  - Page count comes from the MEMT bits of the config page: 1, 8, 64 or 64 pages (4, 32, 256, 256 bytes). Pages that could not be read are zeros. The MEMT bits used are from the tag's answer when it is selected, so page 1 can be zeros in a dump of any size.
  - `Card.Config` is written only when the dump has at least 8 bytes.
- `hitagu`: caller `cmdlfhitagu.c` (`lf hitag htu dump`), via `pm3_save_dump_cb`.
  - `Card.UID`: 6 bytes and `Card.ICR`: 1 byte, both added by a callback because neither is in the pages.
  - `ICR` is bits 9 to 16 of the tag's reply to GET SYSTEM INFORMATION (`htu_select_tag` in `armsrc/hitagu.c`). In the HITAG µ data sheet (Table 44) those are the second byte of the serial number, and the IC reference comes after 48 bits. So `ICR` does not give the type of a tag made by NXP. The firmware appears to be written for 8265 clones; no 8265 was read to check.
  - `Card.Blocks`: integer.
  - Size is (user blocks + 2) × 4 bytes, taken from the start of the device's page array. User blocks by ICR: `10` standard 4, `20` advanced 16, `30` advanced+ 55, `80` (8265) 15. An unknown ICR is saved as standard, 24 bytes, so most dumps of an NXP advanced or advanced+ tag have no block 4 or later.
  - A block of an 8265 that could not be read is zeros.
  - The extra two are not from the tag. The firmware reads only the user blocks into the array, so they are zeros, or on an advanced+ dump the bytes after the 55-block array. The tag's password (block 0xFE) and config (block 0xFF) are not in the file.
- `hitag`: old single type, in every release read from v4.16191 to v4.21611. `Card.UID` = first 4 bytes plus blocks. The loader reads it as Hitag 2 and prints a warning. The size says which tag it is, except at 32 bytes:
  - 48 bytes: Hitag 2, up to v4.18341. The 8 pages and 16 bytes after them that are not from the tag.
  - 32 bytes: Hitag 2 from v4.18589, or Hitag S 256 from v4.20142. A Hitag S has memory type 1 in the low two bits of page 1's first byte, or a page 1 of zeros when that page could not be read. Any other page 1 is a Hitag 2's. Two common Hitag 2 passwords, `4D494B52` (as delivered) and `BDF5E846` (Paxton), also have 1 there. Then the last byte of page 0 can help: on a genuine Hitag S its high digit is 7 to F and its low digit is not 5 or 6 (HITAG S data sheet, 6.1.1). Any other value is a Hitag 2, or a clone of a Hitag S.
  - 4 or 256 bytes: Hitag S, from v4.20142.
  - 24, 68, 72 or 228 bytes: Hitag µ, from v4.20142. `Card.UID` is then block 0, not the tag's UID.
- Loader: one reader for all five; blocks only, `Card` ignored.

### `iclass` (iCLASS, PicoPass)

- Writer: `prepareJSON` case `jsfIclass`. Callers: `CmdHFiClassDump`, `CmdHFiClassDecrypt` and `CmdHFiClassESave` in `cmdhficlass.c`.
- `blocks`: 8 bytes each. Length is set by the caller; normally up to the last application limit, at most 2048 bytes (256 blocks).
- Header blocks, also copied into `Card`:
  - `Card.CSN`: block 0.
  - `Card.Configuration`: block 1. Byte 0 application limit, bytes 1 to 2 OTP, byte 3 block write lock, byte 4 chip config, byte 5 memory config, byte 6 EAS, byte 7 fuses.
  - Page mode = fuses bits 3 to 4. Value 1 is non-secure page mode; 0, 2 and 3 are secure modes.
  - Secure mode: `Card.Epurse` block 2, `Card.Kd` block 3, `Card.Kc` block 4, `Card.AIA` block 5.
  - Non-secure mode: only `CSN`, `Configuration`, and `Card.AIA` from block 2.
- A card never returns its keys. The dump command copies the diversified Kd and Kc the device used into blocks 3 and 4 when it authenticated with them.
- Loader: blocks only.

### `t55x7`, `t5555`

- Writer: `prepareJSON` cases `jsfT55x7`, `jsfT5555`. Caller for `t55x7`: `cmdlft55xx.c` (`lf t55xx dump`). Nothing calls `jsfT5555`, and `loadFileJSONex` has no `t5555` branch.
- `Card.ConfigBlock`: block 0 (4 bytes).
- `blocks`: 12 entries of 4 bytes. Entries 0 to 7 are page 0 blocks 0 to 7 (block 0 is the configuration block). Entries 8 to 11 are page 1 blocks 0 to 3. Datasheet knowledge: page 0 block 7 holds the password when password mode is on, and page 1 blocks 1 to 2 hold factory traceability data.
- Each word is stored most significant byte first, as the client prints it (the command byte-swaps before saving).
- Loader: blocks only.

### ISO 14443-B: `14b v2`, `14b` (old)

- Writer: `prepareJSON` case `jsf14b_v2`. Callers: `cmdhf14b.c` (`hf 14b dump`), `cmdhfxerox.c` (`hf xerox dump`).
- No `Card` member. `blocks`: 4 bytes each; trailing bytes beyond a multiple of 4 are dropped.
- SRx / ST25TB (SRI512, SRIX4K and relatives): memory blocks 0 to last, then one more entry holding system block 0xFF. SRI512 gives 17 entries (16 + system); SRIX4K gives 129 (128 + system). The final `blocks` entry is therefore block 0xFF, not the next memory block.
- Standard ISO 14443-4B cards: the bytes come from ISO 7816 READ BINARY, first transparently, then by short file ID 1 to 30. They are concatenated, so this is file content, not a memory map.
- Xerox: 4-byte blocks of tag memory.
- `14b` (to about v4.16191): `raw` member holding the whole dump. The current loader does not accept `14b`.

### ISO 15693: `15693 v5` (current), `15693 v4`, `15693 v3`, `15693 v2`, `15693`

- Writer: `prepareJSON` cases `jsf15_v4`, `jsf15_v5` through `json15_save_tag`. Callers: `CmdHF15Dump` and `CmdHF15ESave` in `cmdhf15.c`, through `pm3_save_dump_json`, so JSON only, no `.bin`.
- `Card` members (lower-case keys), all hex:
  - `uid`: 8 bytes, least significant byte first, so the last byte is `E0`.
  - `dsfid`, `dsfidlock`, `afi`, `afilock`: 1 byte each.
  - `bytesperpage`: 1 byte.
  - `pagescount`: 2 bytes little-endian in v5, 1 byte in v4. The loader rejects the wrong width.
  - `ic`: 1 byte.
  - `locks`: one byte per page (lock status per block).
  - `random`: 2 bytes. `privacypasswd`: 4 bytes.
  - `state`: 1 byte, the emulator state (0 no field, 1 ready, 2 activated, 3 selected, 4 quiet, which Proxmark3 calls silenced).
- `blocks`: `pagescount` entries of `bytesperpage` bytes.
- Limits: at most 256 pages, page count × page size at most 2048 bytes.
- Loader: `uid`, `bytesperpage` and `pagescount` are required; other `Card` members are optional, but a malformed value is fatal. Pages above `pagescount` are not read. v4 loads with a deprecation warning.
- `15693 v3` (about v4.17511 to v4.17768): `blocks` only, 8 bytes each. `15693 v2`: `blocks` only, 4 bytes each.
- `15693` (to about v4.17140): `raw` only.
- For v2, v3 and `15693` the loader fills an otherwise-empty tag record with `uid` byte 7 = `E0`.

### LEGIC Prime: `legic v2`, `legic` (old)

- Writer: `prepareJSON` case `jsfLegic_v2`. Callers: `CmdLegicDump`, `CmdLegicClone` and `CmdLegicESave` in `cmdhflegic.c`.
- `Card.UID`: first 4 bytes of memory. (Datasheet knowledge: these are the manufacturer code MCD and serial bytes MSN0 to MSN2.)
- `blocks`: 16 bytes each; the last entry holds the remainder. Card sizes MIM22 22 bytes (16 + 6), MIM256 256 bytes, MIM1024 1024 bytes.
- Loader: up to 64 blocks, advancing by actual length, so the short last block is kept exact.
- `legic` (to about v4.16191): `raw` only. Still loaded.

### EM4x05 / EM4x69: `EM4205/EM4305`, `EM4469/EM4569`

- Writer: `prepareJSON` cases `jsfEM4x05`, `jsfEM4x69`. Caller: `cmdlfem4x05.c` (`lf em 4x05 dump`). Always 16 words, 64 bytes.
- EM4205/EM4305 `Card` members: `UID` word 1, `Config` word 4, `Protection1` word 14, `Protection2` word 15.
- EM4469/EM4569 `Card` members: `UID` word 1, `Protection` word 3, `Config` word 4.
- Word 2 is the password: the given password when one was used, otherwise zeros.
- Every word is stored most significant byte first, as printed. The default file name uses word 1 in the same order.
- Loader: blocks only.

### `EM4X50`

- Writer: `prepareJSON` case `jsfEM4x50`. Callers: `CmdEM4x50Dump` and `CmdEM4x50ESave` in `cmdlfem4x50.c`. Always 34 words, 136 bytes.
- `Card` members: `Protection` word 1, `Config` word 2, `Serial` word 32, `UID` word 33. Word 0 is where the tag keeps its password, which it never sends, and the client does not write the password there; words 3 to 31 are user data.
- Bytes are in the order received, the first bit received at the top of the first byte (layouts doc, section 9). The client's own word printout reverses the 4 bytes of each word relative to the file.
- Loader: blocks only; the EM4x50 commands require exactly 136 bytes.

### `topaz` (Topaz / Jewel, NFC Forum Type 1)

- Writer: `prepareJSON` case `jsfTopaz`. Caller: `cmdhftopaz.c` (`hf topaz dump`) via `pm3_save_dump_cb`.
- `blocks`: 8 bytes each. Static memory is 15 blocks (120 bytes); dynamic-memory tags continue from block 0x0F, up to 2048 bytes in total.
- `Card` members:
  - `UID`: 7 bytes, the first 7 bytes of block 0 (UID0 to UID6).
  - `Size`: total memory bytes, 2 bytes little-endian.
  - `H0R1`: HR0 and HR1 header ROM bytes, 2 bytes, added by a callback. Spelled with a zero, not "HR01". Not part of the memory.
- Loader: `H0R1` is required (exactly 2 bytes). `Size` must be at least 120 and a multiple of 8. The blocks read must add up to `Size`.
- Up to and including release v4.23346, the writer took `UID`, `H0R1` and `Size` from the client's tag record and emitted only the 15 static blocks, even when `Size` was larger. The current loader requires the blocks to add up to `Size`, so such files from dynamic-memory tags fail to load. In those releases the `.bin` was the tag record, not the memory.

### `lto` (LTO cartridge memory)

- Writer: `prepareJSON` case `jsfLto`. Caller: `cmdhflto.c` (`hf lto dump`).
- `blocks`: 32 bytes each. The dump buffer is always 8160 bytes (255 blocks), whatever the cartridge size. `dumpLTO` reads blocks 0 to 100 from a type 1 chip (4 KB), 0 to 94 from a type 2 chip (8 KB) and all 255 from any other. The blocks after those are saved as zeros, with nothing to mark them as unread. The default file name uses the first 5 bytes.
- No `Card`. Loader: blocks only.

### `cryptorf`

- Writer: `prepareJSON` case `jsfCryptorf`. Callers: `cmdhfcryptorf.c` (`hf cryptorf dump`, `esave`).
- `blocks`: 8 bytes each. `esave` saves 1024 bytes (128 blocks).
- The `dump` path reads 4-byte blocks with SRx-style commands, ending with system block 0xFF, and saves (last + 1) × 4 bytes. The 8-byte JSON blocks there do not match the read unit, and the system block is not placed after the memory.
- No `Card`. Loader: blocks only.

### `ndef`

- Writer: `prepareJSON` case `jsfNDEF`. Callers: `hf 14a ndefread`, `hf 14b ndefread`, `hf mf ndefread`, `hf mfu ndefread`, `hf mfp ndefread`, `hf st25ta ndefread`, and `hf st25ta esave` (which saves the emulator's NDEF file).
- `Ndef.Size`: integer byte count, as a single top-level key with a dot in it.
- `blocks`: 16-byte pieces; the last piece holds the remainder. What the bytes are depends on the command:
  - `hf 14a ndefread`, `hf 14b ndefread`, `hf st25ta ndefread`: the NDEF message, without the 2-byte length (NLEN) that a Type 4 tag's NDEF file starts with.
  - `hf mf ndefread`, `hf mfp ndefread`, `hf mfu ndefread`: the tag's TLV blocks, with the message inside the NDEF Message TLV (type 0x03). For MIFARE Classic and Plus, the bytes are joined from the data blocks of the NDEF sectors, without the trailers.
  - `hf st25ta esave`: not checked.
- The first byte says which of the two it is. The first record of a message has the message begin bit (0x80) set, and no TLV type can be the first byte of a valid message: 0x00 to 0x03 have that bit clear, and 0xFD and 0xFE would be a chunked record that also ends the message.
- Loader: concatenates blocks; ignores `Ndef.Size`.

### MIFARE Plus keys: `mfpkeys`, `mfp` (old)

- Writer: `prepareJSON` case `jsfMfPlusKeys`. Caller: `mfp_save_aes_keys` in `cmdhfmfp.c`, called from `CmdHFMFPChk` (`hf mfp chk`) and from `CmdHF14AMfAutoPWN` (`hf mf autopwn`, `cmdhfmf.c`). Read back by `cmdhfmfp.c` with `loadFileJSONex`.
- `Card.UID` (7 bytes), `Card.SAK`, `Card.ATQA` (2 bytes, high byte first), `Card.ATS` (when present). Every other FileType but the old `mfdes` has the ATQA low byte first.
- `SectorKeys."S".KeyA`, `SectorKeys."S".KeyB`: 16-byte AES keys, written only for keys found, sectors 0 to 63.
- No memory.
- `mfp` (to about v4.16191) used the same members, with each sector number passed through the function that turns a MIFARE Classic block number into a sector number. So the keys of sectors 0 to 3 are all under `"0"`, those of 4 to 7 under `"1"`, and so on, and each key is that of the highest-numbered sector of the four that had one. The current loader does not accept `mfp`.

### DESFire

All three are JSON only, with no `.bin`.

- `mfdes` (old key file): `prepareJSON` case `jsfMfDesfireKeys`; nothing calls it at this commit. v4.16191 wrote it from `cmdhfmfdes.c`.
  - `Card.UID`, `Card.SAK`, `Card.ATQA` (high byte first, unlike `mfdes v1` and `mfdes v2`), `Card.ATS`.
  - Keys at `DES."N".Key` (8 bytes), `3DES."N".Key` (16), `AES."N".Key` (16), `K3KDES."N".Key` (24).
  - The loader reads only `Card`.
- `mfdes v2` (key file per application): case `jsfMfDesfireKeys_v2`, from `CmdHF14aDesChk` (`hf mfdes chk`).
  - `Card.UID`, `Card.SAK`, `Card.ATQA`, `Card.ATS`.
  - `Applications."AAAAAA"."ALGO"."N".Key`, where AAAAAA is the 6-digit hex AID, ALGO is `DES`, `2TDEA`, `3TDEA` or `AES`, and N is the key number 0 to 13.
- `mfdes v1` (card image): case `jsfMfDesfire_v1`, from `CmdHF14ADesDump` (`hf mfdes dump`) and `CmdHF14ADesESave`; read by `hf mfdes view`. Specified in full in the repo's `doc/mfdes_dump_format.md`.
  - `Version`: integer 1.
  - `Card` members: `UID`, `ATQA`, `SAK`, `ATS`, `VersionHW`, `VersionSW`, `VersionProd`, `Signature` (hex), `FreeMem` (integer).
  - `Applications."AAAAAA"`: application `000000` is the PICC level.
  - Per application: `ISOFileID` (2 bytes), `DFName`, `KeySettings`, `NumKeysRaw`, `NumKeys` (integer), `KeyType` (`des`, `2tdea`, `3tdea`, `aes`), `Authenticated` (boolean), and `Keys."N".Version` / `Keys."N".Key`.
  - `Files."FF"`, where FF is the 2-digit hex file number.
  - Per file: `Type` (`standard`, `backup`, `value`, `linear_record`, `cyclic_record`, `transaction_mac`), `TypeRaw`, `CommMode` (`plain`, `mac`, `plain_rfu`, `encrypt`), `AccessRights` (2 bytes), `AdditionalAccessRights."N"`, `ISOFileID`.
  - Size members: `FileSize` for data files; `LowerLimit`, `UpperLimit`, `LimitedCredit`, `Value` for value files; `RecordSize`, `MaxRecords`, `CurRecords` for record files.
  - `Read` (boolean): when false, a missing `Data` does not mean the file is empty.
  - Contents: `Data` holds the whole file as one hex string. Record files use `Records."N"` instead, one hex string per record, unless the length does not divide evenly.
  - A missing `Key` never means an all-zero key.

### FM11RF08S nonces: `fm11rf08s_nonces`, `fm11rf08s_nonces_with_data`

- Writer: `prepareJSON` cases `jsfFM11RF08SNonces` and `jsfFM11RF08SNoncesWithData`, via `pm3_save_fm11rf08s_nonces`. Callers: `CmdHF14AMfISEN` in `cmdhfmf.c` and `HFMFSENRecover` in `cmdhfmfsen.c`.
- Not a tag dump. `loadFileJSONex` has no branch for it; `client/pyscripts/fm11rf08s_recovery.py` reads it with Python's `json`.
- Members, with S being sectors 0 to 15 plus `32` (the advanced verification sector):
  - `nt."S".a`, `nt."S".b`: 4 bytes each.
  - `nt_enc."S".a`, `nt_enc."S".b`: 4 bytes each.
  - `par_err."S".a`, `par_err."S".b`: 2 bytes, holding four parity bits as nibbles, each `0` or `1`.
- The `with_data` form adds `blocks."0"` to `"63"`, 16 bytes each, a full 1K memory.
- The script's help text shows a jq recipe that produces a derived file with FileType `fm11rf08s_default_nonces` and an `nt` map. That file is made by the user, not by the client.

## Other Proxmark3 JSON that is not a tag dump

| File | Recognise by | Notes |
|---|---|---|
| Preferences (`preferences.json`) | `FileType` = `settings` | Written by `preferences_save_callback` in `client/src/preferences.c`. Keys are literal dotted names (`show.emoji`, etc.). |
| HID SAM credential | `FileType` = `hid credential` | `client/src/hidsio.c`. Members under `Credential`: `Source`, `Bits` (integer), `Binary` (bit string), `PACS`, `MediaType`, `OID`, `UID`, `SIO`, `SIOStartBlock`. Read by its own loader, which checks `FileType`. |
| EMV scan | `File.Created` = ``proxmark3 `emv scan` `` | `client/src/emv/cmdemv.c`. No top-level `FileType`. Members include `Card` and `Application`. |
| Calypso dump | top-level `type` = `calypso-dump`, `profiles` array | `cmdhfcalypso.c`. No `Created` or `FileType`. |
| FeliCa dump | top-level `specification_version`, `product_information`, `container_issue_information`, `systems` array | `cmdhffelica.c`. No `Created` or `FileType`. |
| FIDO parameters and results | `ChallengeParam`, `ApplicationParam`, `KeyHandle`, `PublicKey`, `DER` | `cmdhffido.c` loads a parameter file and writes results into the same object. No `FileType`. |
| Niimbot label tag patcher | reads `mfu` dumps | `client/pyscripts/niimbot_tag_patcher.py` accepts a file with `Created` or `blocks`, requires `FileType` `mfu` and a `blocks` object. A consumer, not a new format. |
| Bundled resources | arrays or objects without `FileType` | `client/resources/*.json` (`aidlist.json`, `mad.json`, `aid_desfire.json`, calypso and felica tables, etc.). |

The whole-repo code search for `FileType` returned 43 files; outside `armsrc/` (firmware SPIFFS file types, unrelated) and `traces/` the hits are the ones above plus `pm3_help2json.py` and `oids.json`, which use the word for other things.

Names checked and not found as JSON at this commit:

- `mfc_default_keys` is a plain-text key dictionary (`client/dictionaries/mfc_default_keys.dic`), one hex key per line.
- No T55xx configuration JSON exists; `lf t55xx` reads and writes only dump files (bin, eml, json).

## Sample files in the repo

`traces/` holds real dumps, useful as test input. Block counts checked:

| File | FileType | Blocks | Block bytes |
|---|---|---|---|
| `traces/hf-14b-D0021F673CB26556-dump.json` | `14b v2` | 129 (SRIX4K, 128 + system block) | 4 |
| `traces/iclass/hf-iclass-dump.json` | `iclass` | 19 | 8 |
| `traces/iclass/hf-iclass-se-weird.json` | `iclass` | 19 | 8 |
| `traces/mifare/ntag216-empty.json` | `mfu` | 231 | 4 |
| `traces/mifare/s20-empty.json` | `mfcard` | 20 (MIFARE Mini) | 16 |
| `traces/mifare/hf-mfdes-ev1-4k-empty.json` | `mfdes v1` | none | |
| `traces/mifare/hf-mfdes-ev1-4k-empty-keys.json` | `mfdes v2` | none | |

The `mfdes v1` sample uses 4-space indent, so indent width is not a signal.

## Notes for a recogniser

- Recognise by `FileType`, not `Created`. Third-party tools may write other `Created` values, and the loader never checks it.
- To build the memory tab, concatenate `blocks."0"`, `blocks."1"` and so on until the first gap. This matches the loader, with one difference: MIFARE Classic zero-pads short blocks, and every other type packs them tight.
- `Card`, `SectorKeys` and the access-condition text are mostly copies of bytes inside `blocks`. Link them to their source bytes rather than showing them twice.
- Members that are not in the memory:
  - `mfu`: `Version`, `TBO_0`, `TBO_1`, `Signature`, counters and tearing flags.
  - `15693 v4` and `v5`: `dsfid`, `afi`, the lock flags, `ic`, `locks`, `random`, `privacypasswd`, `state`.
  - `topaz`: `H0R1` and `Size`.
  - `hitagu`: `UID` and `ICR`.
  - MIFARE Classic, `fudan`, `mfpkeys` and DESFire: `ATQA`, `SAK`, `ATS`.
- Integer (not hex) members: `Card.Blocks` (Hitag), `Version` and `FreeMem` (DESFire v1), `Ndef.Size`, plus the DESFire size and count fields.
- Block counts alone do not identify the tag inside a family. Use the `Card` members: MFU `Version`, iCLASS `Configuration`, Hitag S config page, 15693 `ic` and UID manufacturer byte.
