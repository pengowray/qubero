"""Writes the two synthetic dumps in this folder.

    python3 make.py <output folder>

synthetic-em4305-fdxb.json: an EM4305 set up as an FDX-B animal tag
(Bi-phase, RF/32, default read to word 8), country 999, national ID
123456789012, animal bit set, CRC-16/KERMIT over the 8 data bytes.

synthetic-em4469-em4100.json: an EM4469 set up as an EM4100 tag
(Manchester, RF/64, default read to word 6) with ID 1A2B3C4D5E, and words 0
and 1 locked in its protection word, word 3.

Words are written as numbers whose bit 0 is the first bit the chip sends.
Every value is made up; none comes from a real tag.
"""
import json, sys
out = sys.argv[1]
def kermit(d):
    c=0
    for b in d:
        c^=b
        for _ in range(8): c=(c>>1)^0x8408 if c&1 else c>>1
    return c
def words_from_stream(bits, n):
    ws=[0]*n
    for i,b in enumerate(bits):
        if b: ws[i//32] |= 1<<(i%32)
    return ws
def fdxb(country, national, animal, ext=0, data_block=0):
    v = national | country<<38 | data_block<<48 | animal<<63
    data = v.to_bytes(8,'little')
    crc = kermit(data)
    full = v | crc<<64 | ext<<80
    bits=[0]*10+[1]
    for g in range(13):
        byte=(full>>(8*g))&0xFF
        bits += [(byte>>k)&1 for k in range(8)] + [1]
    assert len(bits)==128
    return words_from_stream(bits,4), crc
def em4100(idv):
    nib=[(idv>>(4*(9-k)))&0xF for k in range(10)]
    bits=[1]*9
    for n in nib:
        row=[(n>>(3-m))&1 for m in range(4)]
        bits += row+[sum(row)%2]
    for c in range(4):
        bits.append(sum((n>>(3-c))&1 for n in nib)%2)
    bits.append(0)
    assert len(bits)==64
    return words_from_stream(bits,2)
def dump(ft, words, card):
    return {"Created":"proxmark3","FileType":ft,"Card":card,
            "blocks":{str(i):"%08X"%w for i,w in enumerate(words)}}
# EM4305 as an FDX-B animal tag: country 999, national ID 123456789012
fw, crc = fdxb(999, 123456789012, 1)
cfg = 15 | 2<<6 | 8<<14
w = [0x00040072, 0x12345678, 0, 0, cfg] + fw + [0]*5 + [0x00008000, 0]
d = dump("EM4205/EM4305", w, {"UID":"12345678","Config":"%08X"%cfg,"Protection1":"00008000","Protection2":"00000000"})
json.dump(d, open(out+"/synthetic-em4305-fdxb.json","w"), indent=2); print("crc %04X"%crc, ["%08X"%x for x in fw])
# EM4469 sending EM4100 ID 1A2B3C4D5E, words 0 and 1 locked
ew = em4100(0x1A2B3C4D5E)
cfg = 31 | 1<<6 | 6<<14
w = [0x00040048, 0x0BADCAFE, 0, 0x00000005, cfg] + ew + [0]*9
d = dump("EM4469/EM4569", w, {"UID":"0BADCAFE","Protection":"00000005","Config":"%08X"%cfg})
json.dump(d, open(out+"/synthetic-em4469-em4100.json","w"), indent=2); print(["%08X"%x for x in ew])
