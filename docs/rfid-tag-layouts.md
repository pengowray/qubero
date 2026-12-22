# RFID and NFC tag memory layouts

Byte layouts of the memory that a tag dump holds, for writing Qubero templates for Proxmark3 (RRG/Iceman) JSON dumps and their binary payloads. Facts only. Proxmark3 is GPL and Qubero is MIT: these notes record format facts (offsets, sizes, meanings) in our own words and copy no code or tables.

Written 2026-12-11.

## How to read this document

- **Checked** means the fact was read from the cited primary source while writing this document.
- **Not checked against source** means the fact comes from memory or from secondary notes. Treat its offsets as a starting point and confirm them against a real dump or the source before relying on a template that uses them.
- Offsets are bytes from the start of the dump unless a row says page, block or word.
- Bit numbers are LSB = bit 0 unless a section says otherwise.
- "Dump order" says how the client stores the memory in its `.bin` and in the JSON `blocks` object.

### Sources opened while writing

| Key | Document |
|---|---|
| [MF1S50] | NXP MF1S50yyX/V1, MIFARE Classic EV1 1K product data sheet, Rev. 3.2, 23 May 2018 |
| [MF1S70] | NXP MF1S70yyX/V1, MIFARE Classic EV1 4K product data sheet (2017) |
| [AN10787] | NXP AN10787, MIFARE Application Directory (MAD), Rev. 7.5, 7 Nov 2023 |
| [AN1305] | NXP AN1305, MIFARE Classic as NFC Type MIFARE Classic Tag, Rev. 1.3 |
| [RTD-SP] | NFC Forum Smart Poster Record Type Definition, 1.0 |
| [NTAG21x] | NXP NTAG213/215/216 product data sheet, Rev. 3.2, 2 June 2015 |
| [MF0ULX1] | NXP MF0ULX1, MIFARE Ultralight EV1 product data sheet, Rev. 3.3, 9 April 2019 |
| [MF0ICU2] | NXP MF0ICU2, MIFARE Ultralight C product data sheet (2026 revision) |
| [ATA5577C] | Microchip ATA5577C data sheet, DS70005357B (2020) |
| [EM4305] | EM Microelectronic 4205-4305-DS-01, Version 6.0, 5 Dec 2018 |
| [EM4450] | EM Microelectronic-Marin EM4450/EM4550 data sheet, Rev. B, 01/03 |
| [HT1] | Philips HT1 MOA3 S30, HITAG 1 Chip Module, Rev. 1.1, 19 August 1997; same page map in the HITAG 1 short data sheet, Rev. 3.1, 10 Dec 2014 |
| [HT2] | Philips HT2 DC20 S20, HITAG 2 Transponders, Product Specification 3.0, July 2006 |
| [HTS] | Philips HITAG S, HTS IC H32/H56/H48, Product Specification Rev. 3.0, 12 Nov 2003 |
| [HTMS] | NXP HITAG µ, HTMS1x01/HTMS8x01, Rev. 3.4, 21 May 2015 |
| [PM3] | Proxmark3 RRG client and firmware source, commit a40cdad2366459a15dcbd8e6505ac9805b2823b6, read for sections 9 and 10 |
| [ST25TB04K] | ST DS11364 Rev 7, ST25TB04K data sheet |
| [Garcia11] | Garcia, de Koning Gans, Verdult, Meriac, "Dismantling iClass and iClass Elite" (USENIX WOOT 2011 version) |
| [LEGIC11] | Plötz and Nohl, "Peeling Away Layers of an RFID Security System", SAR-PR-2011-03 |
| [TOPAZ] | Innovision Research and Technology, Topaz IC Full Datasheet (non-NDA), M2000-1057-02 revision 02, June 2007 |
| [BCM20203T512] | Broadcom, BCM20203T512 (Topaz 512) Advance Data Sheet, 20203T512-DS102-R, January 2011 |
| [FM11RF005M] | Shanghai Fudan Microelectronics, FM11RF005M 512Bits Contactless Smart Card IC Functional Specification, version 1.1, May 2008 |
| [AT88CRF] | Atmel, AT88SC0808CRF, 1616CRF, 3216CRF, 6416CRF and AT88RF04C data sheet, 5276G, January 2014 |
| [bettse] | Eric Betts, public gist on HID iCLASS card types (secondary, community notes) |
| [ECMA-319] | ECMA-319, 384-Track Magnetic Tape Cartridges, Ultrium-1 Format, 1st edition, June 2001 |
| [Fujifilm 08-4] | Fujifilm LTO-CM note 08-4 (memory sizes of LTO-1 to LTO-5) |
| [GA32-0450] | IBM TotalStorage LTO Ultrium Tape Drive: SCSI Reference, GA32-0450-07 (TapeAlert flags) |
| [HP-LTO] | HP LTO Ultrium 5 and LTO Ultrium 6 Tape Drives Technical Reference Manual, Volume 2: Software Integration (March 2010 and October 2012; TapeAlert flags) |
| [WP-11784] | Wikipedia, "ISO 11784 and ISO 11785" (secondary) |

Sources named but not opened (facts from memory, marked "not checked"): NFC Forum Type 1/2/5 Tag specifications, NFC Forum NDEF and RTD specifications, ISO/IEC 15693-3, ISO 11784/11785 themselves, Sony FeliCa Lite-S user's manual, Proxmark3 RRG `doc/` notes and client sources (used only to recall facts such as JSON key names, except in sections 9 and 10).

### Proxmark3 JSON envelope (not checked against source)

The RRG client writes JSON with a common shape. Key names below are recalled, so a later step should confirm them against real dumps before a template depends on them.

| Key | Meaning |
|---|---|
| `Created` | Writer, usually `proxmark3` |
| `FileType` | Dump kind, for example `mfcard`, `topaz`, `legic v2` (older files: `legic`), `fudan` and `cryptorf`. `docs/rfid-proxmark-json.md` has the full list, read from the client's source |
| `Card` | Object of card-level metadata in hex strings (UID, ATQA, SAK, version, signature, configuration) |
| `blocks` | Object mapping decimal block or page number (as a string) to a hex string of that block's bytes |
| `SectorKeys` | MIFARE Classic only: per sector `KeyA`, `KeyB`, `AccessConditions` and a decoded `AccessConditionsText` |

For most families the `blocks` values concatenated in numeric order give the memory image, but the client's `.bin` files are not always the same bytes: some carry a header first (Ultralight/NTAG, section 2). Check each family against a real pair of files.

---

## 1. MIFARE Classic 1K / 4K (and Mini, EV1)

**Dump order:** 16-byte blocks, block 0 first. 1K = 64 blocks (1024 bytes, 16 sectors x 4 blocks) [MF1S50]. 4K = 256 blocks (4096 bytes): sectors 0-31 have 4 blocks, sectors 32-39 have 16 blocks [MF1S70]. Mini = 20 blocks (5 sectors) and 2K = 128 blocks (32 sectors x 4) are not checked.

**Bytes the card never returns:** Key A always reads as zeros from the card, and Key B reads as zeros unless the access bits make it readable [MF1S50]. A dump's trailer keys are filled in by the client from the keys it used to authenticate, so they are client knowledge, not card output.

### Block address helpers

- 4-block sectors: sector `s` (0-31) starts at block `4*s`; trailer at `4*s + 3`.
- 16-block sectors (4K, `s` = 32-39): start block `128 + 16*(s-32)`; trailer at start + 15.
- Byte offset of block `b` = `16*b`.

### Manufacturer block (sector 0, block 0) [MF1S50]

Read-only, programmed at production; access bits do not affect its read-only state.

4-byte UID or NUID:

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | UID / NUID (UID0 first) |
| 4 | 1 | BCC = UID0 ^ UID1 ^ UID2 ^ UID3 |
| 5 | 1 | SAK (usual, not stated by NXP for this block; see note) |
| 6 | 2 | ATQA (usual, byte order varies by vendor; see note) |
| 8 | 8 | Manufacturer data |

7-byte UID:

| Offset | Size | Field |
|---|---|---|
| 0 | 7 | UID (byte 0 = manufacturer code, 0x04 for NXP) |
| 7 | 9 | Manufacturer data |

Note: NXP only says bytes 0-3 (or 0-6) are the UID and the rest is manufacturer data. The BCC at byte 4 for 4-byte UIDs is universal in practice; SAK at byte 5 and ATQA at bytes 6-7 are common on NXP and clone cards but not guaranteed (not checked against source). There is no BCC byte inside block 0 for 7-byte UIDs. A template should show bytes 5-7 as "manufacturer data, often SAK and ATQA" and compare them against the JSON `Card.SAK` and `Card.ATQA`.

ATQA and SAK values [MF1S50, Table 11 and 12]:

| Part | ATQA | SAK | UID |
|---|---|---|---|
| MF1S500yX (1K) | 00 44 | 08 | 7-byte |
| MF1S503yX (1K) | 00 04 | 08 | 4-byte NUID |
| MF1S700yX (4K) | 00 42 | 18 | 7-byte |
| MF1S703yX (4K) | 00 02 | 18 | 4-byte NUID |

ATQA bits 7-8 (ISO numbering, bit 1 = LSB) encode UID size: 00 single (4 bytes), 01 double (7 bytes), 10 triple (10 bytes). Other SAK values seen on Classic-family cards (not checked): 0x09 Mini, 0x88 Infineon 1K, 0x28/0x38 Classic emulation on SmartMX.

### Sector trailer (last block of each sector) [MF1S50]

| Offset | Size | Field |
|---|---|---|
| 0 | 6 | Key A (reads as 00 from the card) |
| 6 | 3 | Access bits |
| 9 | 1 | User byte (GPB); same access rights as bytes 6-8 |
| 10 | 6 | Key B, or data if Key B is readable |

Access byte layout. Each block in the sector has a three-bit condition C1 C2 C3. `Cxy` = bit x of the condition for block y (y = 0, 1, 2 data, 3 trailer). `~` = inverted copy.

| Byte | bits 7-4 | bits 3-0 |
|---|---|---|
| 6 | ~C2 for blocks 3,2,1,0 | ~C1 for blocks 3,2,1,0 |
| 7 | C1 for blocks 3,2,1,0 | ~C3 for blocks 3,2,1,0 |
| 8 | C3 for blocks 3,2,1,0 | C2 for blocks 3,2,1,0 |

Within each nibble the high bit is block 3 and the low bit is block 0. So `C1[b] = (byte7 >> (4+b)) & 1`, `C2[b] = (byte8 >> b) & 1`, `C3[b] = (byte8 >> (4+b)) & 1`. Validity check: `byte6 low nibble == ~C1`, `byte6 high nibble == ~C2`, `byte7 low nibble == ~C3`. A mismatch means the trailer is invalid and a real card would lock the sector (the card blocks the sector on a write of inconsistent bits; not checked).

Worked example: transport value `FF 07 80` gives C1 = 0, C2 = 0, C3 = 0 for blocks 0-2 and C1 C2 C3 = 0 0 1 for the trailer. Transport GPB is `69` [AN10787 says 0x69 marks non-personalised cards].

**16-block sectors (4K sectors 32-39):** the three data-block conditions each govern a group of five blocks: condition 0 covers blocks 0-4 of the sector, condition 1 covers 5-9, condition 2 covers 10-14; condition 3 is the trailer (block 15) [MF1S70 Table 6].

#### Trailer access conditions (C1 C2 C3 for block 3) [MF1S50 Table 7]

| C1 C2 C3 | Key A read | Key A write | Access bits read | Access bits write | Key B read | Key B write |
|---|---|---|---|---|---|---|
| 000 | never | A | A | never | A | A |
| 010 | never | never | A | never | A | never |
| 100 | never | B | A or B | never | never | B |
| 110 | never | never | A or B | never | never | never |
| 001 | never | A | A | A | A | A |
| 011 | never | B | A or B | B | never | B |
| 101 | never | never | A or B | B | never | never |
| 111 | never | never | A or B | never | never | never |

001 is the transport configuration. In 000, 010 and 001 Key B is readable, so it is data and cannot authenticate.

#### Data block access conditions (C1 C2 C3 for blocks 0-2) [MF1S50 Table 8]

| C1 C2 C3 | Read | Write | Increment | Decrement, transfer, restore | Use |
|---|---|---|---|---|---|
| 000 | A or B | A or B | A or B | A or B | transport |
| 010 | A or B | never | never | never | read/write block |
| 100 | A or B | B | never | never | read/write block |
| 110 | A or B | B | B | A or B | value block |
| 001 | A or B | never | never | A or B | value block (non-rechargeable) |
| 011 | B | B | never | never | read/write block |
| 101 | B | never | never | never | read/write block |
| 111 | never | never | never | never | read/write block |

If the trailer makes Key B readable, every "B" in this table becomes unusable.

### Value block [MF1S50 8.6.2.1]

| Offset | Size | Field |
|---|---|---|
| 0 | 4 | value, signed 32-bit little-endian, two's complement |
| 4 | 4 | ~value (bitwise inverse) |
| 8 | 4 | value again |
| 12 | 1 | adr |
| 13 | 1 | ~adr |
| 14 | 1 | adr |
| 15 | 1 | ~adr |

Recognise a value block by `b[0..4] == b[8..12]`, `b[4..8] == ~b[0..4]`, `b[12] == b[14]`, `b[13] == b[15] == ~b[12]`. Example from the data sheet: value 1234567 (0x0012D687) at address 17 is `87 D6 12 00 78 29 ED FF 87 D6 12 00 11 EE 11 EE`.

### MIFARE Application Directory (MAD) [AN10787]

MAD v1 occupies sector 0 blocks 1 and 2. MAD v2 adds sector 16 (0x10) blocks 0, 1 and 2 on 4K cards. Presence and version are in the GPB of sector 0's trailer (byte 9 of block 3).

GPB (sector 0 trailer byte 9):

| Bits | Field | Values |
|---|---|---|
| 7 | DA, MAD available | 1 yes, 0 no MAD |
| 6 | MA, multi-application | 1 multi, 0 mono |
| 5-2 | RFU | |
| 1-0 | ADV, MAD version | 01 = v1 (sectors 1-15), 10 = v2 (sectors 1-39) |

GPB of sector 16's trailer is 0x00 for MAD2. 0x69 means a non-personalised card.

MAD1, sector 0:

| Location | Field |
|---|---|
| block 1 byte 0 | CRC-8 |
| block 1 byte 1 | Info byte |
| block 1 bytes 2-15 | AIDs for sectors 1-7, 2 bytes each |
| block 2 bytes 0-15 | AIDs for sectors 8-15, 2 bytes each |

MAD2, sector 16 (0x10):

| Location | Field |
|---|---|
| block 0 byte 0 | CRC-8 |
| block 0 byte 1 | Info byte |
| block 0 bytes 2-15 | AIDs for sectors 0x11-0x17 |
| block 1 bytes 0-15 | AIDs for sectors 0x18-0x1F |
| block 2 bytes 0-15 | AIDs for sectors 0x20-0x27 |

Each AID is 16 bits stored low byte first. The high byte is the function cluster code, the low byte the application code. There is no AID for sector 16 itself.

Info byte: bits 5-0 point to the card publisher sector (4 bits suffice for MAD1); bits 7-6 RFU. 0x10 and 0x28-0x3F must not be used.

**CRC-8:** polynomial x^8 + x^4 + x^3 + x^2 + 1 (0x1D), MSB-first, no reflection, no final XOR. The note states the preset as 0xE3 in terms of the NXP reader's CRC coprocessor; a plain software CRC needs **initial value 0xC7** to reproduce the note's worked example (checked: the Table 11 sample gives 0x89 with init 0xC7 and 0xA2 with init 0xE3). This matches the catalogued "CRC-8/MIFARE-MAD". Input bytes:
- MAD1: sector 0 block 1 bytes 1-15, then block 2 bytes 0-15 (31 bytes).
- MAD2: sector 16 block 0 bytes 1-15, then blocks 1 and 2 (47 bytes).

Administration AIDs (function cluster 0x00):

| AID | Meaning |
|---|---|
| 0x0000 | sector free |
| 0x0001 | sector defect (keys destroyed or unknown) |
| 0x0002 | sector reserved |
| 0x0003 | additional directory info |
| 0x0004 | card holder information (ASCII) |
| 0x0005 | not applicable (above memory size) |

Function cluster codes (high byte) from AN10787 annex C, a selection: 0x00 card administration, 0x08 airlines, 0x10 railway, 0x12 transport, 0x18 city traffic, 0x20 bus, 0x30 road toll, 0x38 company services, 0x40 city card, 0x47-0x48 and 0x51-0x54 and 0x56 access control and security, 0x49 VIGIK, 0x55 SOAA offline access, 0x58 academic, 0x70 hotel, 0x71 loyalty, 0x88 electronic purse, 0xB8 banking, 0xC8 car parking, 0xE1 NFC Forum. Codes not in the annex are reserved.

NFC Forum NDEF sectors use AID 0xE103 (cluster 0xE1, application 0x03). Because AIDs are stored low byte first, the bytes in the MAD read `03 E1`, and tools often print it as "03E1". Sector 0 Key A for a MAD is the public key `A0 A1 A2 A3 A4 A5` [AN10787 2.5]. MAD sectors for NDEF use the public Key A `D3 F7 D3 F7 D3 F7` (not checked; from the NFC Forum "MIFARE Classic as NFC Type MIFARE Classic Tag" note).

Card holder sector (AID 0x0004) [AN10787 3.5]: each item is a byte whose bits 7-6 give the type (00 surname, 01 given name, 10 sex, 11 other) and bits 5-0 the length, followed by that many ASCII bytes; 0x00 ends the list.

### Magic / clone flags (not checked)

Clone cards ("gen1a", "gen2/CUID", "gen3", "gen4/GTU") allow block 0 writes. Their block 0 often has an invalid BCC or SAK/ATQA that disagree with the JSON card info; a template can flag that rather than reject it.

---

## 2. MIFARE Ultralight family and NTAG21x

**Dump order:** 4-byte pages, page 0 first. Proxmark `mfu` dumps also carry, in `Card` or in a header before the pages in `.bin` files, the GET_VERSION bytes, the 32-byte originality signature, the three one-way counters and tearing flags, and PACK/PWD as the client knew them. The old `.bin` header layout (version 8, TBO 2, TBO 1, pages count, signature 32, counters 3x3, tearing 3) is not checked against source; prefer the JSON fields.

**Bytes the card never returns:** PWD and PACK read as zeros [NTAG21x 8.8.1; MF0ULX1 8.6.1]; Ultralight C key pages 0x2C-0x2F are write-only [MF0ICU2]. Counters are only reachable with READ_CNT.

### Pages 0-3 (all variants) [NTAG21x 8.5.1-8.5.4; MF0ULX1]

| Page | Byte 0 | Byte 1 | Byte 2 | Byte 3 |
|---|---|---|---|---|
| 0 | SN0 (manufacturer, 0x04 NXP) | SN1 | SN2 | BCC0 |
| 1 | SN3 | SN4 | SN5 | SN6 |
| 2 | BCC1 | internal | static lock 0 | static lock 1 |
| 3 | CC0 / OTP | CC1 / OTP | CC2 / OTP | CC3 / OTP |

- UID = SN0..SN6 (7 bytes).
- BCC0 = 0x88 ^ SN0 ^ SN1 ^ SN2 (0x88 is the cascade tag CT).
- BCC1 = SN3 ^ SN4 ^ SN5 ^ SN6.
- Page 3 is OTP (bits only go 0 to 1 by OR-ing writes). On NTAG it is the NFC Forum Type 2 Capability Container; on plain Ultralight it is free OTP (can be a 32-tick counter).

Static lock bytes (page 2 bytes 2-3) [NTAG21x 8.5.2]:

| Byte | Bit 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| lock 0 | L7 | L6 | L5 | L4 | L3 (CC) | BL 15-10 | BL 9-4 | BL CC |
| lock 1 | L15 | L14 | L13 | L12 | L11 | L10 | L9 | L8 |

Lx = page x is read-only. BLx = the lock bits for that range are frozen.

Type 2 Capability Container (page 3):

| Byte | Field | Typical |
|---|---|---|
| 0 | Magic | 0xE1 |
| 1 | Version | 0x10 (1.0) |
| 2 | Data area size / 8 | NTAG213 0x12 (144 B), NTAG215 0x3E (496 B), NTAG216 0x6D (872 B) [NTAG21x Table 4] |
| 3 | Access: high nibble read, low nibble write | 0x00 read/write, 0x0F read-only |

### Variant memory maps

| Variant | Pages | User pages | Dynamic lock page | CFG0 | CFG1 | PWD | PACK | Source |
|---|---|---|---|---|---|---|---|---|
| Ultralight (MF0ICU1) | 16 | 4-15 | none | none | none | none | none | not checked |
| Ultralight EV1 MF0UL11 | 20 | 4-15 | none | 0x10 | 0x11 | 0x12 | 0x13 | [MF0ULX1] |
| Ultralight EV1 MF0UL21 | 41 | 4-35 (0x04-0x23) | 0x24 | 0x25 | 0x26 | 0x27 | 0x28 | [MF0ULX1] |
| NTAG213 | 45 | 4-39 | 0x28 | 0x29 | 0x2A | 0x2B | 0x2C | [NTAG21x] |
| NTAG215 | 135 | 4-129 | 0x82 | 0x83 | 0x84 | 0x85 | 0x86 | [NTAG21x] |
| NTAG216 | 231 | 4-225 | 0xE2 | 0xE3 | 0xE4 | 0xE5 | 0xE6 | [NTAG21x] |
| Ultralight C (MF0ICU2) | 48 | 4-39 (0x04-0x27) | 0x28 (bytes 0-1) | see below | | | | [MF0ICU2] |

Dynamic lock page: bytes 0-2 are lock bits, byte 3 always reads 0xBD on NTAG21x [NTAG21x 8.5.3]. Default 00 00 00. Each "lock" bit makes its page group read-only; each "BL" bit freezes the lock bits for the range named.

NTAG213, page 0x28 [NTAG21x Fig 10]:

| Byte | Bit 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| 0 | pages 30-31 | 28-29 | 26-27 | 24-25 | 22-23 | 20-21 | 18-19 | 16-17 |
| 1 | RFUI | RFUI | RFUI | RFUI | 38-39 | 36-37 | 34-35 | 32-33 |
| 2 | RFUI | RFUI | BL 36-39 | BL 32-35 | BL 28-31 | BL 24-27 | BL 20-23 | BL 16-19 |

NTAG215, page 0x82 [NTAG21x Fig 11]:

| Byte | Bit 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| 0 | pages 128-129 | 112-127 | 96-111 | 80-95 | 64-79 | 48-63 | 32-47 | 16-31 |
| 1 | RFUI | RFUI | RFUI | RFUI | RFUI | RFUI | RFUI | RFUI |
| 2 | RFUI | RFUI | RFUI | RFUI | BL 112-129 | BL 80-111 | BL 48-79 | BL 16-47 |

NTAG216, page 0xE2 [NTAG21x Fig 12]:

| Byte | Bit 7 | 6 | 5 | 4 | 3 | 2 | 1 | 0 |
|---|---|---|---|---|---|---|---|---|
| 0 | pages 128-143 | 112-127 | 96-111 | 80-95 | 64-79 | 48-63 | 32-47 | 16-31 |
| 1 | RFUI | RFUI | 224-225 | 208-223 | 192-207 | 176-191 | 160-175 | 144-159 |
| 2 | RFUI | BL 208-225 | BL 176-207 | BL 144-175 | BL 112-143 | BL 80-111 | BL 48-79 | BL 16-47 |

Page numbers are decimal. MF0UL21 uses lock bytes 2-4 in page 0x24 bytes 0-2 with 2-page granularity from page 0x10 [MF0ULX1 8.5.3]; its bit map (Figure 9) is not transcribed here. Ultralight EV1 static lock bytes match the NTAG table above, with "CC" read as "OTP" [MF0ULX1 Figure 8].

PACK page: bytes 0-1 PACK, bytes 2-3 RFUI. PWD and PACK are stored LSB first in the same byte order used by PWD_AUTH.

### NTAG21x CFG pages [NTAG21x 8.5.7]

CFG0: byte 0 MIRROR, byte 1 RFUI, byte 2 MIRROR_PAGE, byte 3 AUTH0.
CFG1: byte 0 ACCESS, bytes 1-3 RFUI.

MIRROR byte:

| Bits | Field | Values |
|---|---|---|
| 7-6 | MIRROR_CONF | 00 none, 01 UID ASCII mirror, 10 NFC counter mirror, 11 UID and counter |
| 5-4 | MIRROR_BYTE | byte within MIRROR_PAGE where the mirror starts |
| 3 | RFUI | |
| 2 | STRG_MOD_EN | 1 strong modulation (default 1) |
| 1-0 | RFUI | |

MIRROR_PAGE: page where the mirror starts; values above 0x03 enable it. AUTH0: first page needing password; default 0xFF (above the last page means protection off).

ACCESS byte:

| Bits | Field | Values |
|---|---|---|
| 7 | PROT | 0 write protected by password, 1 read and write protected |
| 6 | CFGLCK | 1 CFG0/CFG1 permanently locked (PWD/PACK still writable) |
| 5 | RFUI | |
| 4 | NFC_CNT_EN | 1 NFC counter enabled |
| 3 | NFC_CNT_PWD_PROT | 1 READ_CNT needs password |
| 2-0 | AUTHLIM | 000 unlimited attempts, else maximum failed attempts |

Defaults: PWD FF FF FF FF, PACK 00 00.

### Ultralight EV1 CFG pages [MF0ULX1 8.5.6]

CFG0: byte 0 MOD, bytes 1-2 RFUI, byte 3 AUTH0. MOD bit 2 = STRG_MOD_EN (high-capacitance variants only); other bits RFUI.
CFG1: byte 0 ACCESS, byte 1 VCTID (response to VCSL), bytes 2-3 RFUI. ACCESS bit 7 PROT, bit 6 CFGLCK, bits 2-0 AUTHLIM; other bits RFUI.

Three 24-bit one-way counters exist outside the page map (READ_CNT/INCR_CNT only).

### Ultralight C configuration [MF0ICU2 7.5]

| Page | Content |
|---|---|
| 0x28 | bytes 0-1 lock bytes 2-3; bytes 2-3 not used (data sheet says byte 3 always reads 0xBD) |
| 0x29 | bytes 0-1 16-bit one-way counter |
| 0x2A | byte 0 AUTH0 (valid 0x03-0x30; 0x30 disables protection) |
| 0x2B | byte 0 AUTH1: bit 0 = 1 write restricted only, 0 read and write restricted |
| 0x2C-0x2F | 16-byte 3DES key, write-only. Stored per page in reverse byte order: page 0x2C holds bytes 7, 6, 5, 4 of Key1, counting from 0, so for Key1 = 00 01 .. 07 it reads `07 06 05 04` |

At delivery pages 0x2C-0x2F read as the ASCII text "BREAKMEIFYOUCAN!" (page 0x2C = `42 52 45 41`) [MF0ICU2 Table 13]; because of the reversed layout the key value itself is that text reversed within each 8-byte half.

### GET_VERSION response (8 bytes) [NTAG21x 10.1; MF0ULX1 Table 15]

| Byte | Field | NTAG213 | NTAG215 | NTAG216 | MF0UL11 | MF0UL21 |
|---|---|---|---|---|---|---|
| 0 | fixed header | 00 | 00 | 00 | 00 | 00 |
| 1 | vendor ID | 04 | 04 | 04 | 04 | 04 |
| 2 | product type | 04 (NTAG) | 04 | 04 | 03 (Ultralight) | 03 |
| 3 | product subtype | 02 (50 pF) | 02 | 02 | 01 (17 pF) / 02 (50 pF) | 01 / 02 |
| 4 | major version | 01 | 01 | 01 | 01 (EV1) | 01 |
| 5 | minor version | 00 | 00 | 00 | 00 | 00 |
| 6 | storage size | 0F | 11 | 13 | 0B | 0E |
| 7 | protocol | 03 (ISO 14443-3) | 03 | 03 | 03 | 03 |

Storage size byte: bits 7-1 = n; user memory is 2^n bytes if bit 0 = 0, between 2^n and 2^(n+1) if bit 0 = 1. Ultralight (original) and Ultralight C do not answer GET_VERSION. Other values seen (not checked): NTAG210 `00 04 04 01 01 00 0B 03`, NTAG212 `... 0E 03`, NTAG I2C and Ultralight Nano have their own subtype bytes.

The originality signature (READ_SIG) is a 32-byte ECC signature over the UID (secp128r1 for NTAG21x/EV1; not checked).

---

## 3. HID iCLASS / PicoPass

**Dump order:** 8-byte blocks, block 0 first. 2KS = 32 blocks (256 bytes), 16KS = 256 blocks (2 KB per page, up to 8 pages on 16K/8x2 cards; page selection not covered) [Garcia11 Fig. 1]. Proxmark JSON `Card` carries CSN, configuration, e-purse, Kd, Kc, AIA (key names not checked).

**Bytes the card never returns:** blocks 3 and 4 (keys) read as `FF` x 8 in secured-page mode; a dump that shows key values got them from the client (not checked). Blocks in application 1 (HID application) need authentication with the diversified debit key.

### Block map [Garcia11]

| Block | Content | Public? |
|---|---|---|
| 0 | CSN, card serial number (8 bytes) | yes |
| 1 | Configuration | yes |
| 2 | e-Purse; also the card challenge used in authentication | yes |
| 3 | Kd, debit key for application 1 (diversified) | no |
| 4 | Kc, credit key for application 2 (diversified) | no |
| 5 | Application Issuer Area (AIA) | yes |
| 6 .. limit | Application 1 (HID access control application) | Kd auth |
| limit+1 .. end | Application 2 (user defined) | Kc auth |

The application 1 limit comes from block 1 byte 0. On HID 2KS cards it is 0x12, so application 1 is blocks 6-18 and application 2 is blocks 19-31 [Garcia11 Fig. 1 gives 6..18 and 19..n].

In non-secured page mode (fuses, see below) there is no authentication and blocks 3-5 are plain data (not checked).

### Block 1, configuration (not checked against source; from the PicoPass layout as used by the Proxmark client)

| Byte | Field |
|---|---|
| 0 | Application limit (last block of application 1) |
| 1-2 | OTP |
| 3 | Block write lock (one bit per block 6-12 area; not checked) |
| 4 | Chip configuration |
| 5 | Memory configuration (encodes 2K, 16K, 32K) |
| 6 | EAS |
| 7 | Fuses |

Fuses byte: bit 7 FPERS (1 = personalisation mode, 0 = application mode); bits 6-5 coding (protocol selection); bits 4-3 crypt (11 secured page with keys not locked, 10 secured page with keys locked, 01 non-secured page, 00 no authentication); bits 2-1 FPROD; bit 0 RA (read access). A common HID 2KS block 1 is `12 FF FF FF 7F 1F FF 3C`.

### Blocks 6-9, HID legacy credential [bettse; secondary]

Card kinds:
- **Legacy:** PACS data in blocks 6-9, no SIO.
- **SR (SIO ready):** blocks 6-9 as legacy, plus an SIO from block 10 onward.
- **SE (SIO enabled):** application 1 from block 6 onward holds the SIO (ASN.1 DER, starts with a SEQUENCE tag); no legacy block 7.
- **Seos:** not PicoPass at all (ISO 14443A smart card); out of scope.

Block 6 (access control configuration), byte offsets within the block:

| Byte | Bits | Field |
|---|---|---|
| 4 | 7-5 | page number |
| 4 | 4-0 | block number |
| 5 | 3-2 | folder number |
| 5 | 1-0 | password encryption type |
| 6 | 7 | has sentinel bit |
| 6 | 6-5 | user ID block offset |
| 6 | 3-0 | PIN size |
| 7 | 7-4 | application subtype (1 standard, 2 config) |
| 7 | 3-2 | application type (1 access control, 2 config card base, 3 config card extension) |
| 7 | 1-0 | encryption type |

A typical legacy block 6 is `03 03 03 03 00 03 E0 17`. [bettse] says byte 7 = 0x17 means blocks 7-9 are encrypted, and lists encryption type values 0 none, 1 DES, 2 2K3DES, others RFU. Those disagree: 0x17 has bits 1-0 = 11, a value the list calls RFU. Read 0x17 as "3DES-encrypted" (it is the value seen on real encrypted cards) and treat the bit-field list as unconfirmed until a real sample settles it. 0x14 (bits 1-0 = 00) is read as unencrypted (not checked).

Block 7: PACS (Wiegand) bits, right-aligned, preceded by a single 1 sentinel bit. Strip leading zeros and the first 1 to get the Wiegand bit string (length is not stored). Encrypted per block with 3DES (ECB, 8-byte block) under the HID transport key when byte 7 of block 6 says so. Block 8 can continue long PACS data (uncommon). Block 9: other data and the PIN if used. Blocks 7-9 of an unused or blank card are often `FF`-filled or zero.

The SIO is not encrypted at the block level but is signed (HID SIO format is proprietary; only the outer DER structure can be parsed).

**Partly covered:** block 1 sub-fields, memory configuration values, the e-purse internals and the 16K page layout are not checked against the PicoPass data sheet.

---

## 4. T5577 / ATA5577C / T55xx (125 kHz carrier for EM410x, HID Prox, FDX-B and others)

**Memory** [ATA5577C 3.12]: 11 blocks of 33 bits: one lock bit plus 32 data bits. Page 0 has blocks 0-7, page 1 has blocks 0-3 (block 0 of page 1 addresses page 0 block 0).

| Page / block | Content |
|---|---|
| 0 / 0 | Configuration (mode register), not sent in regular read |
| 0 / 1-6 | User data, sent in order up to MAXBLK |
| 0 / 7 | User data, or the password when PWD = 1 |
| 1 / 1-2 | Traceability data, factory locked |
| 1 / 3 | Analogue front-end option register (option key 6 or 9 activates) |

**Dump order (not checked):** Proxmark `t55xx` dumps store 12 32-bit words, big-endian hex, lock bits dropped: page 0 blocks 0-7, then page 1 blocks 0-3. The data sheet numbers bits 1-32 from the MSB of a block (bit 0 is the lock bit). Below, bit numbers are for the 32-bit word as an integer, bit 31 = first transmitted data bit = data sheet bit 1.

Traceability (page 1 blocks 1-2, 64 bits) [ATA5577C 3.13]: ACL 0xE0 (MSB of block 1), manufacturer 0x15, 5-bit chip ID (00001 ATA5577M1, 00010 ATA5577M2), 3-bit IC revision, then 40 bits of lot (BCD year digit, 2-bit quarter, 14-bit number), 5-bit wafer, 15-bit die number.

### Block 0, basic mode

Checked against [ATA5577C Figure 4-2] (data sheet bit k = integer bit 32-k) and agrees with the known working values `00148040` (EM410x, RF/64 Manchester), `00107060` (HID, RF/50 FSK2a) and `000880E8` (RF/32 Manchester, MAXBLK 7, ST).

| Bits | Field | Values |
|---|---|---|
| 31-28 | Master key | 6 = test mode access disabled; 6 or 9 with bit 17 set = extended mode; other values disable extended mode and init delay |
| 27-21 | must be 0 | |
| 20-18 | Bit rate | 0 RF/8, 1 RF/16, 2 RF/32, 3 RF/40, 4 RF/50, 5 RF/64, 6 RF/100, 7 RF/128 |
| 17 | X-mode flag | 0 in basic mode |
| 16-12 | Modulation | 0 direct, 1 PSK1, 2 PSK2, 3 PSK3, 4 FSK1, 5 FSK2, 6 FSK1a, 7 FSK2a, 8 Manchester, 16 Bi-phase, 24 reserved |
| 11-10 | PSK carrier | 0 RF/2, 1 RF/4, 2 RF/8, 3 reserved |
| 9 | AOR, answer on request | |
| 8 | must be 0 in basic mode (OTP in X-mode) | |
| 7-5 | MAXBLK | last block sent in regular read |
| 4 | PWD, password mode | password in page 0 block 7 |
| 3 | ST, sequence terminator | |
| 2-1 | must be 0 in basic mode | |
| 0 | Init delay (about 67 ms) | |

### Block 0, extended mode (master key 6 or 9, bit 17 = 1) [ATA5577C Figure 4-3]

Bits 27-24 must be 0. Bits 23-18 hold a 6-bit rate n, bit rate RF/(2n+2). Bits 16-12 modulation: as basic mode except 16 = Bi-phase and 24 = Differential Bi-phase. Bits 11-10 PSK carrier, bit 9 AOR, bit 8 OTP, bits 7-5 MAXBLK, bit 4 PWD, bit 3 sequence start marker, bit 2 fast downlink, bit 1 inverse data, bit 0 init delay. Example `903F0082`: master key 9, n = 15 (RF/32), X-mode, bi-phase, MAXBLK 4, inverse data: the usual FDX-B setting.

### Payloads carried in T5577 data blocks

| Payload | Usual block 0 | Blocks used |
|---|---|---|
| EM4100/EM410x | `00148040` (RF/64 Manchester, MAXBLK 2) | 1-2 (64 bits) |
| HID Prox (26 to 37 bit) | `00107060` (RF/50 FSK2a, MAXBLK 3) | 1-3 (96 bits) |
| FDX-B | `903F0082` (RF/32 bi-phase inverted, X-mode, MAXBLK 4) | 1-4 (128 bits) |
| Indala 64 | `00081040` (RF/32 PSK1; not checked) | 1-2 |

The data blocks hold the raw over-the-air bit stream (sent MSB of block 1 first), so the template for each payload reads bits across block boundaries. Sections 5, 6 and 7 give those bit streams.

---

## 5. EM4100 / EM410x (125 kHz read-only ID) (not checked against source)

64-bit frame, transmitted first to last; usually Manchester at RF/64 (also RF/32, RF/16):

| Bits | Field |
|---|---|
| 0-8 | Header, nine 1 bits |
| 9-58 | 10 rows of 5 bits: 4 data bits (MSB first) then 1 even-parity bit for that row |
| 59-62 | 4 column parity bits (even parity over each column of the 10 data nibbles) |
| 63 | Stop bit, 0 |

The 40 data bits are 8-bit version or customer ID (first two nibbles) and a 32-bit ID (last eight nibbles). The usual decimal display of the ID is the 32-bit value, or the last 24 bits split as 8-bit "facility" and 16-bit number. In T5577 blocks 1-2 the frame starts at bit 31 of block 1, so a valid block 1 starts with `FF8...` (nine 1s then a 0-or-1 data bit).

---

## 6. HID Prox (H10301 26-bit and longer) as FSK data (not checked against source)

Wiegand H10301, 26 bits, transmitted MSB first:

| Bit | Field |
|---|---|
| 0 | Even parity over bits 1-12 |
| 1-8 | Facility code (8 bits) |
| 9-24 | Card number (16 bits) |
| 25 | Odd parity over bits 13-24 |

HID Prox over-the-air frame (96 bits, FSK2a RF/50): 8-bit preamble `00011101` (0x1D), then 88 bits that Manchester-encode 44 data bits (0 sent as `01`, 1 as `10`). For formats up to 37 bits the 44 data bits are leading zeros, a single 1 sentinel, then the Wiegand bits right-aligned, so the sentinel's position gives the format length. For 26-bit cards a further fixed bit is set ahead of the sentinel (the exact header pattern needs a real dump). A 26-bit card therefore gives T5577 block 1 = `1D555555`-like (0x1D then Manchester zeros, each 0 as binary 01 = hex 5 per two bits). Other formats (Corporate 1000 35-bit, H10304 37-bit, and so on) differ in field widths and parity spans; list them per format when templates are written.

---

## 7. FDX-B, ISO 11784/11785 animal and PIT tags (partly checked: [WP-11784])

134.2 kHz, ASK, differential bi-phase coding, bit time 0.23845 ms (RF/32) [WP-11784]. Telegram 128 bits:

| Part | Bits |
|---|---|
| Header | 11 bits: `00000000001` |
| Data | 104 bits sent in 13 groups of 8, each group followed by a control bit `1` (117 bits) |

The 104 data bits, in order of transmission, LSB of each field first:

| Data bit | Width | Field |
|---|---|---|
| 0-37 | 38 | National identification code (0 to 274 877 906 943) |
| 38-47 | 10 | Country code (ISO 3166 numeric, or 900-998 manufacturer code, 999 test; ranges not checked) |
| 48 | 1 | Data block present (extra data follows in the 24-bit extension) |
| 49-62 | 14 | Reserved (ISO 11784 amendments subdivide part of this into retagging counter and user information; not checked) |
| 63 | 1 | Animal application indicator |
| 64-79 | 16 | CRC over bits 0-63 |
| 80-103 | 24 | Extension (application data, used when bit 48 is set; also carries temperature on some sensor tags; not checked) |

[WP-11784] confirms the field order and widths and a 16-bit CCITT CRC; it does not give the CRC parameters. CRC (not checked): CRC-16 with polynomial 0x1021, bits processed LSB first (reflected, "CRC-16/KERMIT"), initial value 0, computed over the 8 data bytes as sent.

Display: country code as 3 digits, national ID as 12 digits, for example `999 000000012345`. Half-duplex HDX tags carry the same 64-bit code in a different 112-bit telegram (8-bit start `01111110`) [WP-11784].

---

## 8. EM4205 / EM4305 (and EM4469) [EM4305]

**Memory:** 16 words of 32 bits, numbered 0-15. Bits within a word are numbered 0-31 and sent LSB first.

| Word | Content | Access |
|---|---|---|
| 0 | Chip type, resonant capacitor, customer code (user-rewritable) | RW |
| 1 | UID, 32 bits, factory | read only |
| 2 | Password | write only |
| 3 | User | RW |
| 4 | Configuration word | RW |
| 5-13 | User (288 bits), part of the default read message | RW |
| 14 | Protection word 1 | read, Protect command |
| 15 | Protection word 2 | read, Protect command |

Word 0 (bit `ctN` = bit N): ct1-ct4 chip type; ct5-ct6 resonant capacitor; ct9-ct18 customer code (default 0x200, ct18 is the MSB); ct0, ct7, ct8, ct19-ct31 reserved 0.

The data sheet's bit order and the Proxmark3 client's disagree. Qubero uses the client's, which reads ct4 and ct6 as the high bits: chip type 8 is EM4205, 9 EM4305, 4 EM4469, 12 EM4369 (no value is known for EM4569); capacitor 1 is 250 pF, 2 is 210 pF, 3 is 330 pF. Read with ct1 and ct5 as the high bits instead, EM4205 is 1 and the 210 pF and 250 pF values swap. The public sample (chip type 1001, capacitor 11) reads the same either way.

Configuration word 4 (bit `coN` = bit N):

| Bits | Field | Values |
|---|---|---|
| co0-co5 | Data rate n, LSB at co0 | rate RF/(2n+2): n = 3 RF/8, 7 RF/16, 15 RF/32, 19 RF/40, 31 RF/64 |
| co6-co9 | Encoder | co6 set (value 1) Manchester, co7 set (value 2) Bi-phase |
| co10-co11 | 0 | |
| co12-co13 | Delayed On | 00 none, 01 BP/8, 10 BP/4, 11 none (RF/40: 8 or 16 RF clocks) |
| co14-co17 | LWR, last word of default read (5-13) | co17 MSB |
| co18 | Read login | 1 = Read Word needs login except words 0, 1 |
| co19 | 0 | |
| co20 | Write login | 1 = writes need login |
| co21-co22 | 0 | |
| co23 | Disable command accepted | |
| co24 | RTF, reader talks first | |
| co25 | 0 | |
| co26 | Pigeon mode | word 5, then 16 LSBs of words 6 and 7, repeated |
| co27-co31 | 0 | |

Protection register (active word of 14/15): pr0-pr13 write-protect words 0-13; pr14 protects the register itself; pr15 marks which of words 14/15 is active (the other reads all zeros); pr16-pr31 unused.

Payloads: words 5 onward hold the default read stream (for example an FDX-B frame in 4 words with bi-phase RF/32, or EM410x in 2 words with Manchester RF/64), sent LSB of word 5 first.

**Dump order (not checked):** Proxmark `em4x05` dumps store 16 words as 8 hex digits each. Whether the client shows each word as the integer (bit 0 = LSB) or in transmission order needs a real dump to settle; check word 1 against the UID the client prints.

EM4469/EM4569 share this command set and memory map closely (the data sheet says EM4205/4305 are compatible with EM4469/4569); differences not covered.

---

## 9. EM4x50 (EM4450 / EM4550) [EM4450]

Only the EM4450/EM4550 data sheet was read. Other EM4x50 chips, such as the EM4150, were not checked against their own.

34 words of 32 bits, 136 bytes. [EM4450] "Memory Organisation", Fig. 5:

| Word | Content |
|---|---|
| 0 | Password (write only) |
| 1 | Protection word |
| 2 | Control word |
| 3-31 | User data (928 bits) |
| 32 | Device serial number (laser programmed, read only) |
| 33 | Device identification (laser programmed, read only) |

| Protection word bits | Meaning |
|---|---|
| 0-7 | First word read protected |
| 8-15 | Last word read protected |
| 16-23 | First word write inhibited |
| 24-31 | Last word write inhibited |

| Control word bits | Meaning |
|---|---|
| 0-7 | First word read: the first word the chip sends in standard read mode |
| 8-15 | Last word read. Both are 33 or less, and the first is not after the last |
| 16 | Password check, 1 = on |
| 17 | Read after write, 1 = on |
| 18-31 | User available |

- A read-protected word is sent as zeros until the reader logs in with the password. Words 1 and 2 can be read protected too, so zeros there can mean that they were not read.
- Words 0 to 2 always need the password to be written. If they are write inhibited, they cannot be changed again.
- Each word is sent as four bytes, each followed by a row parity bit, then a column parity byte and a 0 stop bit. A dump stores the data bytes only.

**Order in a Proxmark3 dump.** The chip sends bit 0 of a word first (Fig. 6), and the client stores the first bit received as the top bit of the first byte [PM3]. So bit n of a word is bit 7 - n % 8 of byte n / 8, and each 8-bit word number in words 1 and 2 has its bits in the opposite order: word 31 (0x1F) is the byte `F8`. The client reverses the same two bytes of the control word before it uses them, and tests bits 16 and 17 as the top two bits of the third byte. Its emulator takes the write-inhibited range from bytes 0 and 1 of the protection word, which disagrees with the data sheet and with the client's own printout.

**Not checked:** what a chip sends in place of word 0. The data sheet says only that the password cannot be read out. A dump in RfidResearchGroup/proxmark3 issue 1684 has zeros there, but its reporter found that the tag was not an EM4x50.

---

## 10. Hitag 1, Hitag 2, Hitag S, Hitag µ [HT1, HT2, HTS, HTMS]

All have pages (Hitag µ: blocks) of 32 bits. A Proxmark3 dump has the bytes of each page in the order the tag sends them, with the first bit received as the top bit of the first byte [PM3].

### Hitag 2 [HT2 5.1-5.3]

8 pages.

| Page | Password mode | Crypto mode |
|---|---|---|
| 0 | Serial number, read only | the same |
| 1 | Password RWD, which the reader sends | Key, low 32 bits |
| 2 | Reserved | 2 reserved bytes, then the high 16 bits of the key [PM3] |
| 3 | Byte 0: configuration. Bytes 1-3: password TAG, which the tag sends | the same |
| 4-7 | User data | the same |

| Configuration bit | Meaning |
|---|---|
| 0 | 0 Manchester, 1 biphase, for answers to commands |
| 2-1 | 0 public mode B, 1 public mode A, 2 public mode C, 3 Hitag 2 |
| 3 | 0 password mode, 1 crypto mode |
| 4 | Pages 6 and 7 read only |
| 5 | Pages 4 and 5 read only |
| 6 | Page 3 read only. One-time programmable |
| 7 | Page 1 cannot be read or written. Page 2 is read only in password mode, and cannot be read or written in crypto mode. One-time programmable |

- Values the data sheet gives: 0x06 password mode, 0x0E crypto mode, 0x02, 0x00 and 0x04 public modes A, B and C.
- As delivered: password RWD or key low `4D494B52`, key high `4F4E`, password TAG `AA4854`.
- Public mode A sends pages 4 and 5, like an EM H400x (EM4100) tag. Mode B sends pages 4 to 7 as ISO 11784/11785 (FDX-B) data. Mode C sends pages 4 to 7 like a PCF793x.
- Data sheet section 5.2.3 names bit 1 where it warns about making page 3 read only. The figure above it has bit 6.
- The password mode layout was checked against two public dumps (RfidResearchGroup/proxmark3 issues 1981 and 2702).
- [PM3] only: the order of page 2 in crypto mode; that public modes send the pages in the order a dump has them (from the client's simulator); and that a crypto-mode dump holds the reader's key in pages 1 and 2, and zeros in any other page, when the tag does not answer for a page.

### Hitag S [HTS 6, 8.1, 8.2, 12]

1, 8 or 64 pages. Each page is sent least significant byte first and each byte most significant bit first (12.1), so a dump has CON0 as the first byte of page 1. Checked against a public dump of a Hitag S 256 (Proxmark/proxmark3 issue 932, which prints the bytes of each page in the opposite order): pages 4 and 5 are an EM4100 ID with every parity right.

The most significant byte of the UID, the fourth in a dump, is a product identifier (6.1.1). On a Hitag S its high digit is 7 to F and its low digit is not 5 or 6. The byte can rule out a genuine Hitag S but not another tag: the Proxmark3 client lists Hitag 2 types with the high digits 1 to 9 [PM3]. Clones do not follow the rule: one F8310 has 4 as the high digit (RfidResearchGroup/proxmark3 issue 2904).

| Page | Plain mode | Authentication mode |
|---|---|---|
| 0 | UID | UID |
| 1 | CON0, CON1, CON2, reserved | CON0, CON1, CON2, PWDH0 |
| 2 | User data | PWDL0, PWDL1, KEYH0, KEYH1 |
| 3 | User data | KEYL0 to KEYL3 |
| 4-63 | User data | User data |

| Bits | Name | Meaning |
|---|---|---|
| CON0 1-0 | MEMT | 0: 32 bits. 1: 256 bits. 2: 2048 bits. 3: reserved |
| CON0 7-2 | RES | Reserved. 82xx clones use some of them [PM3] |
| CON1 7 | AUT | 1 = authentication mode |
| CON1 6 | TTFC | Coding in TTF mode: 0 Manchester, 1 biphase |
| CON1 5-4 | TTFDR | 0: 4 kbit/s. 1: 8 kbit/s. 2: 2 kbit/s. 3: 2 kbit/s and Pigeon Race Standard |
| CON1 3-2 | TTFM | 0: off. 1: pages 4 and 5. 2: pages 4 to 7. 3: page 4 |
| CON1 1 | LCON | 1 = CON1 read only and CON2 one-time programmable |
| CON1 0 | LKP | 1 = password and key cannot be read or written; in plain mode, pages 2 and 3 read only |
| CON2 7-0 | LCK7-LCK0 | 1 = read only: pages 4-5, 6-7, 8-11, 12-15, 16-23, 24-31, 32-47, 48-63. With TTFDR 3, the last 2 bytes of page 5 (Data 2 and Data 3) stay writable |

With AUT and LKP both 1, the client does not read pages 2 and 3, and the dump has zeros there. A page that failed to read is zeros too [PM3]. With AUT and LKP both 1 the tag sends FF in place of PWDH0 when it is selected (11.4). Proxmark3's emulator also sends FF there when page 1 is read and AUT is 1.

On 82xx clones marked 8268 or F8310, page 2 is one 4-byte password, which the reader sends by writing it to page 64 (Proxmark3, `doc/magic_cards_notes.md`).

### Hitag 1 [HT1 5.1, 5.3.2, 5.5]

64 pages in 16 blocks of 4. Page 0 serial number, 1 configuration, 2 Key A, 3 Key B, 4 Logdata 1B, 5 Logdata 0A, 6 Logdata 1A, 7 Logdata 0B. Pages 8 to 15 are secret user data, 16 to 31 secret or public, 32 to 63 public. Keys can only be written.

| Configuration bit | Meaning |
|---|---|
| Byte 0, bits 0-5 | Blocks 7, 6, 5, 4, 3, 2 in that order: 1 read/write, 0 read only |
| Byte 0, bit 6 | Keys: 1 write only, 0 no access |
| Byte 0, bit 7 | Logdata: 1 read/write, 0 no access |
| Byte 1, bit 0 | Blocks 4 to 7: 1 public, 0 secret |
| Byte 1, bit 4 | 1 = configuration page read/write, 0 = read only for good |
| Byte 1, other bits | Reserved |
| Bytes 2 and 3 | Free for the user |

**Not checked:** which of the four bytes the tag sends first. The data sheet does not say, and no Proxmark3 command writes a Hitag 1 dump, so the template shows the page as bytes.

### Hitag µ [HTMS 9, 14]

4 user blocks (standard, IC reference 0x10), 16 (advanced, 0x20) or 55 (advanced+, 0x30). Block 0xFF is the configuration and 0xFE the password; neither is in a dump. The UID is 48 bits. Blocks 0 to 3 are the 128 bits of ISO 11784/11785 data the tag sends in TTF mode.

The tag sends each block least significant bit first (section 10 of the data sheet), so each byte of a dump has its bits in the opposite order to the block's bit numbers. Proxmark3's firmware reverses the bits of each configuration byte for the same reason. The TTF data is decoded as it stands in the dump.

| Configuration byte 0 | Meaning |
|---|---|
| Bits 1-0 | Data rate: 2, 4 or 8 kbit/s |
| Bit 2 | 0 Manchester, 1 biphase |
| Bit 3 | Password needed to write blocks 0 to 3 |
| Bit 4 | Password needed to write blocks 4 to 15 |
| Bit 5 | Password needed to write block 16 and up |
| Bit 6 | Password needed to read and write block 16 and up |

The IC reference is in the reply to GET SYSTEM INFORMATION, after the 40-bit serial number and the 8-bit manufacturer code (Table 44). Proxmark3 reads it from bits 9 to 16, which are the second byte of the serial number, so `Card.ICR` does not give the type of a tag made by NXP. The dump then has 4 user blocks for most tags, and blocks 4 and up are missing from it.

[PM3] only: IC reference 0x80, an 8265 clone with 15 user blocks, and an EM4100 ID in blocks 0 and 1 of such a clone. Rev. 3.4 of the data sheet was read; a later revision could not be opened.

---

## 11. LEGIC Prime (MIM22 / MIM256 / MIM1024) [LEGIC11]

Source [LEGIC11]: Henryk Plötz and Karsten Nohl, "Peeling Away Layers of an RFID Security System", SAR-PR-2011-03, sections 3.1 and 4, with their EUSecWest 2010 slides where noted. What a dump holds was read from the Proxmark3 client at commit a40cdad2.

Byte-addressed memory, 22, 256 or 1024 bytes.

| Offset | Size | Field |
|---|---|---|
| 0 | 1 | MCD, manufacturer code |
| 1 | 3 | MSN, serial number |
| 4 | 1 | MCC, CRC-8 of bytes 0-3. Bytes 0-4 are read-only |
| 5-6 | 2 | DCF, decremental field, low byte first. 0xFFFF on a new tag, at most 0xEA60 on a data card, 0xF000 and up on a master token |
| 7-8 | 2 | 9F FF on a segmented card. Otherwise byte 7 is RD (bit 7), WRC (bits 4-6) and WRP (bits 0-3), and the stamp or data starts at byte 8 |
| 9-12 | 4 | 00 00 00 11 on a segmented card, meaning not known |
| 13 | 1 | BCK0: bit 7 dirty, bits 0-6 number of the segment whose header is backed up, from 1 |
| 14-18 | 5 | BCK1-5: a copy of that segment's header and its CRC |
| 19 | 1 | CRC of bytes 13-18 |
| 20-21 | 2 | 00 00, meaning not known |
| 22 onward | | Segments |

**Segment header**, 5 bytes: length low byte; length high 4 bits in bits 0-3, bit 6 set when the segment is valid and clear when it is deleted, bit 7 set on the last segment; WRP, the length of the write-protected area, which includes the stamp; WRC (the stamp's length) in bits 4-6 and RD in bit 7; CRC-8 of bytes 0-3 of the memory and then the four header bytes. The length counts the header. The data starts with the stamp. Only LEGIC's readers obey WRP, WRC and RD.

**XOR:** the tag stores every byte from byte 22 on XORed with byte 4 (the MCC). `hf legic dump` saves the bytes as the tag stores them, and `hf legic dump --de` saves them with the XOR undone. The file does not say which. The header CRC is over the bytes with the XOR undone, so it tells the two apart. A byte that was never written is 00 on the tag, and equals the MCC after `--de` (`cmdhflegic.c`, Proxmark3 issue 1255). A 00 that a LEGIC reader wrote is stored as the MCC, and is 00 after `--de`. This is separate from the stream that obfuscates the radio link, which the reader always undoes.

**CRC-8/LEGIC:** polynomial 0x63, initial value 0x55, reflected, and the bits of the result reversed. Check value 0xC6.

**Master token** (a card without segments): byte 5 bit 7 OLE, bits 0-6 type (0x00-0x2F IAM, 0x30-0x6F SAM [slides], 0x70-0x7F GAM, with 0x31 SAM63 and 0x30 SAM64); byte 6 is 0xFC minus the stamp's length; byte 7 as above, with the stamp's length in WRP; stamp from byte 8; byte 21 is the CRC-8 of bytes 0-3, 6, 5, 7 and the stamp.

Not checked: whether an unsegmented data card has the XOR on its bytes from 22 on, the initial value of the CRC in byte 19, and the Proxmark3 client's "XAM" token type (0xEC in byte 6).

---

## 12. ST25TB / SRIX4K / SRT512 (ISO 14443B, ST) [ST25TB04K]

**Memory (ST25TB04K, SRIX4K):** 128 blocks of 32 bits, plus system block 255 and a 64-bit ROM UID. Blocks are transmitted least significant byte first, each byte LSB first, so a dump's block bytes are b7-b0, b15-b8, b23-b16, b31-b24 (little-endian 32-bit word).

| Block | Content |
|---|---|
| 0-4 | Resettable OTP area, 5 x 32-bit Boolean words (bits only go 1 to 0 except on reload) |
| 5 | Count-down counter, initial 0xFFFFFFFE |
| 6 | Count-down counter, initial 0xFFFFFFFF; a specific update reloads (erases) blocks 0-4 |
| 7-15 | EEPROM, lockable via OTP_Lock_Reg |
| 16-127 | EEPROM user area |
| 255 | System area, whole block OTP: bits 31-24 OTP_Lock_Reg; the rest is a 0 field followed by ST-reserved bits (the data sheet table does not make the boundary clear) |

OTP_Lock_Reg: bit 24 = 0 write-protects blocks 7 and 8; bits 25-31 = 0 protect blocks 9-15 respectively. Lock bits cannot be erased.

UID (64 bits, sent UID0 = LSB first): MSB byte 0xD0, then manufacturer 0x02 (ST), then product code (0x1F for ST25TB04K), then 40-bit serial. Other product codes (not checked): SRIX4K 0x03 with a 6-bit code field, SRT512 0x0C, ST25TB512-AT 0x1B, ST25TB02K 0x3F. Smaller parts (SRT512, ST25TB512) have 16 blocks.

---

## 13. Topaz, NFC Forum Type 1 Tag [TOPAZ]

Source [TOPAZ]: Innovision Research and Technology, "Topaz IC Full Datasheet (non-NDA)", M2000-1057-02 revision 02, June 2007, sections 6, 7, 14 and 15. Facts marked [BCM20203T512] are from the Topaz 512 data sheet, sections 2, 5 ("Lock Control/Status Bits") and 8, and those marked [nci] from Android 13's libnfc-nci (`tags_defs.h`, `rw_t1t.cc`).

**Topaz 96 (TPZ-201):** 15 blocks of 8 bytes, 120 bytes:

| Block | Content |
|---|---|
| 0x0 | bytes 0-6 UID, byte 7 reserved. The manufacturer code, 0x25, is byte 6 |
| 0x1-0xC | User memory (96 bytes). On an NDEF tag, block 0x1 bytes 0-3 are the capability container: E1, version 0x10 (0x11 is newer), memory size / 8 - 1 (0x0E for 120 bytes), access 0x00 read and write or 0x0F read only [nci] |
| 0xD | Reserved for internal use |
| 0xE | bytes 0-1 lock bits, bytes 2-7 OTP (48 bits that can only be set) |

Lock bits: LOCK-0 bit n locks block n. LOCK-1 bits 0-6 lock blocks 0x8-0xE, and bit 7 is not used on a Topaz 96. 1 is locked, and a lock bit can't be cleared. From the factory the two bytes are 01 60: blocks 0x0, 0xD and 0xE locked.

**Topaz 512 (BCM20203T512)** [BCM20203T512]: 64 blocks, 512 bytes. Blocks 0x0-0xE as above, except that LOCK-1 bit 7 locks block 0xF. From the factory LOCK-0 and LOCK-1 are 01 E0: blocks 0x0, 0xD, 0xE and 0xF locked. Block 0xF has OTP-6 and OTP-7 in bytes 0-1 (16 more OTP bits) and LOCK-2 to LOCK-7 in bytes 2-7, one bit for each of blocks 0x10-0x3F. Blocks 0x10-0x3F are user memory (384 bytes). A tag set up for NDEF data has the size byte 0x3F in its capability container, then the TLVs `01 03 F2 30 33` (Lock Control, byte 122) and `02 03 F0 02 03` (Memory Control, byte 120). The NDEF data goes from block 0xC straight to block 0x10.

**Header ROM:** HR0 and HR1 come from the RID command and are not in the memory. HR0 is 0x11 on a Topaz 96 and 0x12 on a Topaz 512 [BCM20203T512]. HR1 is reserved, and readers should ignore it.

Not checked: the NFC Forum's Type 1 Tag specification was not opened, and nothing was found on how Jewel tags differ.

---

## 14. NDEF on tags: TLVs and Capability Containers (partly checked)

Checked: the TLV types of MIFARE Classic [AN1305 2.2], and of Type 2 and Type 5 tags against the names in `tags_defs.h` of Android's libnfc-nci; the record header flags, the URI prefixes, the UTF-8 text record and the Android application record against `NdefRecord.java` in Android 13; Smart Poster records [RTD-SP]. Not checked: the NFC Forum's Type 1, 2 and 5 Tag, NDEF, URI RTD and Text RTD specifications were not opened, and the UTF-16 bit of a text record is from memory.

### TLV blocks (Type 1, 2, MIFARE Classic NDEF sectors, Type 5)

MIFARE Classic and Type 5 tags have only the NULL, NDEF Message, Proprietary and Terminator TLVs. Type 1 and Type 2 tags have all six.

| T | Name | Notes |
|---|---|---|
| 0x00 | NULL | no length byte, padding |
| 0x01 | Lock Control | 3-byte value: position (page/byte offset nibbles), size in bits, bytes-per-page and bytes-locked-per-bit exponents |
| 0x02 | Memory Control | 3-byte value: reserved area position and size |
| 0x03 | NDEF Message | value is an NDEF message |
| 0xFD | Proprietary | |
| 0xFE | Terminator | no length byte |

Length: one byte 0x00-0xFE, or 0xFF followed by a 2-byte big-endian length.

### NDEF record

| Field | Size |
|---|---|
| Header: MB 0x80, ME 0x40, CF 0x20, SR 0x10, IL 0x08, TNF bits 2-0 | 1 |
| Type length | 1 |
| Payload length | 1 if SR else 4 (big-endian) |
| ID length | 1 if IL |
| Type, ID, payload | as given |

TNF: 0 empty, 1 NFC Forum well-known (`U` URI, `T` text, `Sp` Smart Poster), 2 media type (RFC 2046), 3 absolute URI, 4 NFC Forum external type, 5 unknown, 6 unchanged (chunks), 7 reserved. URI record: first payload byte is an abbreviation code (0x00 none, 0x01 `http://www.`, 0x02 `https://www.`, 0x03 `http://`, 0x04 `https://`, 0x05 `tel:`, 0x06 `mailto:`, up to 0x23). Text record: status byte bit 7 = UTF-16, bits 5-0 language code length, then language code, then text.

A Smart Poster's payload is an NDEF message of its own: one URI record, and optionally text records (titles), an action record (type `act`, 1 byte: 0 open, 1 save for later, 2 open for editing), a size record (type `s`, 4 bytes, big-endian) and a type record (type `t`, a media type). An Android application record has the external type `android.com:pkg`, and its payload is the app's package name.

### Type 2 CC: see section 2.

### Type 5 CC (ISO 15693 tags), block 0 [AN4911]

The CC length follows MLEN in byte 2, not the magic byte: either magic can have a 4-byte or an 8-byte CC.

| Byte | Field |
|---|---|
| 0 | Magic: 0xE1 (1-byte block addresses) or 0xE2 (2-byte block addresses) [AN4911 3.1] |
| 1 | bits 7-6 major version (01 for 1.x), 5-4 minor version, 3-2 read access (00 always, 10 proprietary, others RFU), 1-0 write access (00 always, 01 RFU, 10 proprietary, 11 never) [AN4911 table 5] |
| 2 | MLEN: data area size / 8. 0x00 means the CC is 8 bytes and MLEN is in bytes 6-7 |
| 3 | Feature flags: bit 0 MBREAD supported, bit 3 lock block supported, bit 4 special frame, others RFU [AN4911 table 6] |
| 4-5 | (8-byte form) RFU |
| 6-7 | (8-byte form) MLEN, big-endian |

The NDEF TLV starts right after the CC.

### MIFARE Classic NDEF

NDEF sectors have MAD AID 0xE103 (bytes `03 E1`, section 1); sector Key A `D3 F7 D3 F7 D3 F7`; the GPB of NDEF sectors gives a version and access nibble (0x40 read/write). TLVs run across the data blocks of the NDEF sectors in order, skipping trailers and, on a 4K card, the MAD in sector 16. The NDEF sectors are contiguous, and sectors 15 and 17 count as next to each other [AN1305]. Key A and the GPB values are not checked.

---

## 15. ISO 15693 generic (vicinity cards: ICODE SLIX, Tag-it, LRI, ST25DV, ...) (not checked against source)

**UID:** 64 bits. MSB byte 0xE0, then the IC manufacturer code (ISO 7816-6: 0x04 NXP, 0x07 TI, 0x02 ST, 0x16 EM, 0x05 Infineon), then 48-bit serial. On the air and in many raw responses it is sent LSB first, so raw byte order is reversed from display order (`E0 04 ...` displayed).

**Memory:** N blocks of B bytes (usually 4; some 8 or 32). Proxmark `15693` dumps store blocks in order, and may carry a per-block security status byte (lock status) alongside each block (not checked).

**Get System Information response** (after the flags byte):

| Field | Size | Present when info flag bit |
|---|---|---|
| Info flags | 1 | always (bit 0 DSFID, bit 1 AFI, bit 2 memory size, bit 3 IC reference) |
| UID | 8 | always, LSB first |
| DSFID | 1 | bit 0 |
| AFI | 1 | bit 1 |
| Memory size | 2 | bit 2: byte 0 = number of blocks - 1; byte 1 bits 4-0 = block size in bytes - 1 |
| IC reference | 1 | bit 3 |

AFI high nibble: 0 all families, 1 transport, 2 financial, 3 identification, 4 telecommunication, 5 medical, 6 multimedia, 7 gaming, 8 data storage, 9 item management, A express parcels, B postal, C airline bags, D-F RFU. Low nibble selects a sub-family (0 = all).

DSFID: application-defined data storage format ID, 0x00 when unused.

---

## 16. FeliCa Lite-S (not checked against source)

16-byte blocks addressed by block number:

| Block | Name | Content |
|---|---|---|
| 0x00-0x0D | S_PAD0-13 | User data |
| 0x0E | REG | Register: 4-byte REG-A, 4-byte REG-B, 8-byte REG-C (decrement-only value) |
| 0x80 | RC | Random challenge (write only) |
| 0x81 | MAC | MAC (read only) |
| 0x82 | ID | bytes 0-7 IDm-derived ID (manufacture ID / card ID), bytes 8-9 DFC, rest arbitrary |
| 0x83 | D_ID | IDm and PMm |
| 0x84 | SER_C | System code (2 bytes) |
| 0x85 | SYS_C | System code |
| 0x86 | CKV | Card key version |
| 0x87 | CK | Card key (write only) |
| 0x88 | MC | Memory configuration: bytes 0-1 per-S_PAD read-only flags, byte 2 SYS_OP (0x01 = NDEF), byte 3 RF_PRM, bytes 5-6 MAC_A requirement flags, others |
| 0x90 | WCNT | Write counter (3 bytes) |
| 0x91 | MAC_A | MAC with write counter |
| 0x92 | STATE | Authentication state |
| 0xA0 | CRC_CHECK | |

When MC SYS_OP = 0x01, block 0 holds the NFC Forum Type 3 attribute information block (version, Nbr, Nbw, Nmaxb, write flag, RW flag, Ln (3 bytes), checksum (2 bytes, sum of bytes 0-13)). **Partly covered.**

---

## 17. LTO Cartridge Memory (LTO-CM) [ECMA-319, annex D]

13.56 MHz chip in LTO tape cartridges, read by the Proxmark `hf lto` commands in 32-byte blocks. The LTO-1 format, with the cartridge memory in annex D, is a public standard: ECMA-319, *384-Track Magnetic Tape Cartridges, Ultrium-1 Format*, 1st edition (June 2001). Later generations are checked only where this section says so.

**Memory size:** 4 KB for LTO-1 to LTO-3, 8 KB for LTO-4 and LTO-5 [Fujifilm 08-4], 16 KB for LTO-6 to LTO-8 and 32 KB for LTO-9 (both from secondary sources). Byte 5 of block 0 has the size in units of 1,024 bytes.

**Dump:** the client always saves 8,160 bytes (255 blocks), starting from zeros. It reads 101 blocks of a type 1 chip (4 KB), so the dump has zeros from byte 3,232 on that were never read. It reads 95 blocks of a type 2 chip (8 KB), so the same is true from byte 3,040 on. It reads all 255 of any other chip, so a 16 KB memory is cut at byte 8,160 [`cmdhflto.c`]. Qubero shows blocks of zeros after the last block that the client reads as missing. When block 0 or its chip type is missing, it goes by the 95 blocks of a type 2 chip.

All numbers are big-endian but for the chip's serial number.

| Bytes | Meaning |
|---|---|
| 0-3 | Chip serial number, low byte first; the top 4 bits are the chip's manufacturer |
| 4 | XOR of bytes 0-3 |
| 5 | Memory size, in units of 1,024 bytes |
| 6-7 | Chip type: 1 for 4 KB, 2 for 8 KB, 3 for 16 KB. ECMA-319 has 1 only. 2 was seen on a real LTO-4 cartridge. `cmdhflto.c` has 3 without a size, so 16 KB is not checked |
| 8-31 | Manufacturer's information |
| 32 | Last write-inhibited block |
| 33 | 1 when block 1 is write-inhibited (cartridge initialised) |
| 34-35 | Reserved |
| 36- | Protected page table |

**Page tables:** 4-byte entries (page version 4 bits, page id 12 bits, start address 16 bits), then a 4-byte CRC. The last entry has id 0xFFF. In the protected table its address is where the unprotected page table starts. Empty entries (0xFFE) can come before it. Pages have no unused bytes between them, so a page ends where the next one starts.

**Pages:** each starts with its version and id (u16) and its length (u16), and all but the tape write pass and the tape directory end with a CRC. Lengths are for LTO-1.

| Id | Bytes | Page |
|---|---|---|
| 0x001 | 64 | Cartridge manufacturer's information: manufacturer, serial number, cartridge type, date, tape length |
| 0x002 | 64 | Media manufacturer's information |
| 0x101 | 64 | Initialisation data |
| 0x102 | 48 | Tape write pass |
| 0x103 | 1,552 | Tape directory: 96 entries of 16 bytes, each with its own CRC |
| 0x104 | 64 | EOD (end of data) information |
| 0x105 | 32 | Cartridge status and tape alert flags; thread count (number of loads) at byte 12 |
| 0x106 | 384 | Mechanism related |
| 0x107 | 128 | Suspended append writes |
| 0x108-0x10B | 64 each | Usage information for the last four loads, with lifetime totals |
| 0x200 | 1,056 | Application specific |
| 0xFFC, 0xFFD | | Pad, defect. An entry with the same address as the next one has no page |

**Later generations:** LTO-2 has page versions above 0 (0x1001 with the same layout; 0x1103, a 1,808-byte directory of 64 entries), seen in published memories of real cartridges. The 96-byte usage page comes from one open source reader (`flipper-lto-cm-reader`).

**Cartridge type codes:** seen in data from real cartridges: 0x01 for LTO-1 and 0x08 for LTO-4 (Proxmark3 issues 1026 and 1048), and 0x02 for LTO-2. The authors of `flipper-lto-cm-reader` tested it on LTO-5 (0x10) and cleaning cartridges (0x8000). The codes of LTO-3 and LTO-6 to LTO-9, and the WORM bit, come from that reader alone. `hp-tape-tools` disagrees: from 3 up it reads the low byte as the generation number, which does not fit the real LTO-4 cartridge.

The module doc of `crates/core/src/formats/rfid/lto.rs` has the sources and what is not checked.

**CRC:** not a CRC-32. A Reed-Solomon (N, N-4) code over GF(256) with polynomial x^8 + x^4 + x^3 + x^2 + 1 (0x11D), generator x^4 + a^201 x^3 + a^246 x^2 + a^201 x + 1 and initial value 0 [ECMA-319, 13.2]. Checked against published values from real LTO-2 memories: `FF` x 8 then `00` x 16 gives `23 DD 6C CC`.

Qubero checks this CRC (`Checksum::ReedSolomonLto`) in a dump and in a memory on its own:

| CRC | Bytes it covers | Source |
|---|---|---|
| Page table | All entries, with the end entry | [ECMA-319], and the traces of real LTO-1 and LTO-4 cartridges |
| Page table that starts with a pad entry without a page | All entries after the first | One real LTO-4 cartridge, whose table lists no pages. Not checked when the table has pages |
| Page | All bytes of the page before the CRC | [ECMA-319]. Right in published memories, except that the application specific page could not be compared |
| Tape directory, LTO-1 | The 12 bytes of the wrap section before the CRC | [ECMA-319] |
| Tape directory, LTO-2 | The 12 bytes of the header before the CRC, and for each wrap the 24 bytes before its CRC | Published memories only |

A page CRC of 0 is not checked, because the client saves zeros for blocks that it does not read. The 64-byte status page, the 96-byte usage page and pages with an unknown layout are not checked, because no source says what their CRCs cover.

---

## 18. Fudan FM11RF005M [FM11RF005M]

Source [FM11RF005M]: Shanghai Fudan Microelectronics, "FM11RF005M 512Bits Contactless Smart Card IC Functional Specification", version 1.1, May 2008, section 5.1, Tables 5-1 and 5-2.

ISO 14443-A, 16 blocks of 4 bytes, 64 bytes. Authentication is MIFARE Classic's three-pass exchange.

| Block | Content | Without authentication | After authentication |
|---|---|---|---|
| 0 | bytes 0-1 customer ID (CID), bytes 2-3 manufacturer ID (MID) | read | read |
| 1 | chip serial number | read | read |
| 2-7 | data | read | read and write |
| 8-15 | data | none | read and write |

The specification does not say where the key is kept, or how it is changed.

**`fudan` dumps:** `hf fudan dump` (Proxmark3 at commit a40cdad2) doesn't authenticate. It reads 8 blocks from an FM11RF005M, FM11RF005SH or FM11RF08SH and 64 blocks from an FM11RF008M, and keeps 4 bytes of each. The file does not say which chip it read. The JSON file is written from the wrong bytes (see `docs/rfid-proxmark-json.md`), and only the `.bin` file has the tag's memory. A block that the client could not read has other bytes in the `.bin` file, and nothing marks it.

Not checked: no data sheet was found for the FM11RF005SH, FM11RF008M or FM11RF08SH, so it is not known whether the FM11RF005SH has the FM11RF005M's layout.

---

## 19. CryptoRF (AT88SC0808CRF, 1616CRF, 3216CRF, 6416CRF and AT88RF04C) [AT88CRF]

Source [AT88CRF]: Appendices C, D, E.2, G, H and M, Tables I-3 to I-5 and J-8 to J-10, and T.1. ISO 14443-B. User memory is 4, 8 or 16 zones, 512 bytes to 8 KiB in all. Configuration memory is 256 bytes:

| Offset | Size | Field |
|---|---|---|
| 0x00 | 4 | PUPI |
| 0x04 | 4 | APP. Its last byte is a density code from Atmel: 0x22 AT88RF04C, 0x33 0808, 0x44 1616, 0x54 3216, 0x64 6416. A card's maker can change it |
| 0x08 | 1 | RBmax, the largest frame, in the high 4 bits |
| 0x09 | 1 | AFI |
| 0x0A | 2 | MTZ, memory test zone, open to any reader |
| 0x0C | 4 | CMC, card manufacturer code. AT88RF04C: 2 bytes of CMC and then 2 of HWR, 0xC2 and the revision |
| 0x10 | 8 | UDSN, read-only. The first 41 bits are the serial number and the other 23 are lot data. Not unique on tags made before July 2008 |
| 0x18 | 1 | DCR, device configuration register |
| 0x19 | 7 | Nc, identification number |
| 0x20 | 32 | An access register and a password register for each zone. AT88RF04C: an access register and a key register for each of 4 zones |
| 0x40 | 16 | Issuer code |
| 0x50 | 64 | 4 times: authentication attempt counter (1), cryptogram (7), session key (8) |
| 0x90 | 32 | Secret seeds G0 to G3 |
| 0xB0 | 64 | 8 password sets: attempt counter (1) and write password (3), attempt counter (1) and read password (3). AT88RF04C: sets 0, 1, 2 and 7 only |
| 0xF0 | 16 | Nobody can read or write these bytes |

In the access registers and the DCR, an option is on when its bit is 0.

**`cryptorf` dumps:** no Proxmark3 command (commit a40cdad2) saves the configuration memory. `hf cryptorf dump` saves 64 or 512 bytes, read 4 at a time with the read command of ST's SRx tags. At that commit it sends bytes from its own stack in place of the command (issue 4064, fixed by pull request 4062). `hf cryptorf esave` saves 1024 bytes of the Proxmark3's emulator memory.

Not checked: which bit of byte 0x15 is the last of the serial number, and the default of the DCR's EGTL bit, which the data sheet gives as both 0 and 1.

---

## Coverage summary

Three tiers:
- **Verified:** read from a primary source while writing; ready for templates.
- **Complete, unverified:** every field a template needs is listed, but from memory or secondary notes; check against a real dump first.
- **Partial or stub:** fields missing or uncertain.

| Family | Tier | Gaps |
|---|---|---|
| MIFARE Classic 1K/4K: block 0, trailer, access bits, 4K grouping, value block | Verified [MF1S50, MF1S70] | SAK/ATQA inside block 0 is convention, not NXP-specified |
| MAD v1/v2, CRC, GPB, cluster codes | Verified [AN10787] | NDEF Key A `D3F7..` not checked |
| NTAG213/215/216 incl. dynamic locks, CFG, GET_VERSION | Verified [NTAG21x] | |
| Ultralight EV1 | Verified [MF0ULX1] | MF0UL21 dynamic lock bit map not transcribed |
| Ultralight C | Verified [MF0ICU2] | |
| T5577 memory, traceability, block 0 basic and X-mode | Verified [ATA5577C] | Proxmark dump word order not checked |
| EM4205/EM4305 | Verified [EM4305] | Proxmark word bit order in dumps not checked |
| ST25TB04K | Verified [ST25TB04K] | other product codes and smaller parts not checked |
| iCLASS block map | Verified [Garcia11] | |
| Topaz 96 and Topaz 512 | Verified [TOPAZ, BCM20203T512] | the NFC Forum's Type 1 Tag specification was not opened |
| LEGIC Prime | Verified [LEGIC11] | XOR on unsegmented cards, the backup CRC's initial value and bytes 9-12 not checked |
| FM11RF005M | Verified [FM11RF005M] | FM11RF005SH, FM11RF008M and FM11RF08SH not checked |
| CryptoRF configuration memory | Verified [AT88CRF] | no dump with it was found |
| FDX-B field layout | Verified only against a secondary source [WP-11784] | CRC parameters and reserved-bit split not checked |
| EM410x, HID Prox 26-bit | Complete, unverified | HID 44-bit header pattern needs a real dump |
| ISO 15693 system info, AFI, UID | Complete, unverified | |
| NDEF TLVs and records, Type 2 CC, Type 5 CC | Complete, unverified | section 14 says which TLV and record facts were checked, and against what |
| iCLASS block 1, blocks 6-9 | Partial | secondary sources; encryption-type bits contradict |
| EM4x50 | Verified [EM4450] | no real dump seen |
| Hitag 2, Hitag S | Verified [HT2, HTS] | checked against public dumps of a Hitag S 256 and of two Hitag 2 in password mode; no crypto mode or public mode dump seen. Section 10 lists what is from the Proxmark3 source only |
| Hitag µ | Verified [HTMS] | no real dump seen; section 10 lists what is from the Proxmark3 source only |
| Hitag 1 | Page map and configuration bits verified [HT1] | the order the configuration page's bytes are sent in |
| FeliCa Lite-S | Partial | from memory |
| LTO-CM: LTO-1 pages, page tables and CRC | Verified [ECMA-319] | compared with traces of a real LTO-1 and LTO-4 cartridge. The LTO-4 page table's CRC leaves out the first entry, which ECMA-319 does not describe |
| LTO-CM: LTO-2 and later | Partial | 96-byte usage page and most cartridge type codes from one source; LTO-2 directory fields not named |
