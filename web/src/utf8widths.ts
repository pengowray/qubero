// How many bytes each character of a line of UTF-8 takes, for a line whose
// bytes are not all UTF-8.
//
// Such a line reads as text with U+FFFD in it, and that character says nothing
// about how many bytes it stands for: one for a byte no character has, up to
// three for a character cut short, and three for a U+FFFD that is in the file.
// So the widths are counted from the bytes. The bytes are divided the way the
// core does it (`String::from_utf8_lossy`) and the way `TextDecoder` does it,
// which is the way the Unicode standard recommends: the bytes that could have
// begun a character are one U+FFFD, and any other byte is one of its own.

export function utf8Widths(bytes: Uint8Array): number[] {
  const out: number[] = [];
  for (let at = 0; at < bytes.length; ) {
    const first = bytes[at] ?? 0;
    const length = first >= 0xc2 && first <= 0xdf ? 2 : first >= 0xe0 && first <= 0xef ? 3 : first >= 0xf0 && first <= 0xf4 ? 4 : 1;
    // What the second byte can be depends on the first: not a longer spelling
    // of a character that has a shorter one, not a surrogate, and not past the
    // last code point.
    const low = first === 0xe0 ? 0xa0 : first === 0xf0 ? 0x90 : 0x80;
    const high = first === 0xed ? 0x9f : first === 0xf4 ? 0x8f : 0xbf;
    let width = 1;
    for (; width < length; width++) {
      const byte = bytes[at + width] ?? 0;
      if (byte < (width === 1 ? low : 0x80) || byte > (width === 1 ? high : 0xbf)) break;
    }
    out.push(width);
    at += width;
  }
  return out;
}
