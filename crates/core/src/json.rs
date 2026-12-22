//! A JSON reader that keeps the place of everything it reads.
//!
//! Formats embed JSON: a safetensors file is a header of it and then the
//! weights it describes. Reading such a header with a library would give the
//! values and lose where in the file each one sits, and a hex editor needs
//! both. So this parses by hand and hands back the byte range of every value,
//! counted from the start of the text it was given.
//!
//! Numbers come back as integers when they are written as integers and fit,
//! since a length or an offset read as a float would lose digits at the sizes
//! these files reach.

/// One JSON value and where its text sits: `start..end` are byte offsets from
/// the start of the text parsed, and cover the value alone. A member's key and
/// the punctuation around it are outside its value's range.
///
/// `outer_start` is where the member this value belongs to begins, which is
/// the quote of its key for a member of an object and the value itself for
/// everything else. That is what lets a listing give a member the bytes a
/// reader would point at and call the member: the key, the colon, the value,
/// and the comma after it, rather than the value alone with the syntax around
/// it falling through as bytes nothing describes.
#[derive(Debug, Clone, PartialEq)]
pub struct Val {
    pub kind: Kind,
    pub start: usize,
    pub end: usize,
    pub outer_start: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Kind {
    /// Members in the order the file wrote them, which is the order the
    /// offsets in a safetensors header run in.
    Object(Vec<(String, Val)>),
    Array(Vec<Val>),
    Text(String),
    Int(i128),
    Float(f64),
    Bool(bool),
    Null,
}

/// What kind of value a node holds, without the value itself. A parsed tree
/// lives apart from the template, and this is what a node carries so its type
/// column can say `object` where its neighbour says `number`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The whole text, read as the one value it holds.
    Doc,
    Object,
    Array,
    Text,
    Number,
    Bool,
    Null,
}

impl Shape {
    /// Whether a node of this shape holds other values.
    pub fn composite(self) -> bool {
        matches!(self, Shape::Doc | Shape::Object | Shape::Array)
    }

    pub fn name(self) -> &'static str {
        match self {
            Shape::Doc => "json",
            Shape::Object => "object",
            Shape::Array => "array",
            Shape::Text => "string",
            Shape::Number => "number",
            Shape::Bool => "bool",
            Shape::Null => "null",
        }
    }
}

impl Kind {
    pub fn shape(&self) -> Shape {
        match self {
            Kind::Object(_) => Shape::Object,
            Kind::Array(_) => Shape::Array,
            Kind::Text(_) => Shape::Text,
            Kind::Int(_) | Kind::Float(_) => Shape::Number,
            Kind::Bool(_) => Shape::Bool,
            Kind::Null => Shape::Null,
        }
    }
}

impl Val {
    /// The values inside this one, in order, with the name each is known by:
    /// a member's key, or an element's index written out.
    pub fn children(&self) -> Vec<(String, &Val)> {
        match &self.kind {
            Kind::Object(m) => m.iter().map(|(k, v)| (k.clone(), v)).collect(),
            Kind::Array(a) => a.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
            _ => Vec::new(),
        }
    }

    pub fn child_count(&self) -> usize {
        match &self.kind {
            Kind::Object(m) => m.len(),
            Kind::Array(a) => a.len(),
            _ => 0,
        }
    }

    pub fn child(&self, i: usize) -> Option<&Val> {
        match &self.kind {
            Kind::Object(m) => m.get(i).map(|(_, v)| v),
            Kind::Array(a) => a.get(i),
            _ => None,
        }
    }

    /// Where child `i` begins as a member: its key for an object, its value
    /// for an element of an array.
    pub fn child_outer_start(&self, i: usize) -> Option<usize> {
        self.child(i).map(|v| v.outer_start)
    }

    /// What child `i` is called: its key, or its index written out.
    pub fn child_name(&self, i: usize) -> Option<String> {
        match &self.kind {
            Kind::Object(m) => m.get(i).map(|(k, _)| k.clone()),
            Kind::Array(a) => (i < a.len()).then(|| i.to_string()),
            _ => None,
        }
    }

    /// Which child is called `name`: a key for an object, an index written as
    /// a number for an array. This is what lets a template say
    /// `data_offsets.0` and reach the first of the two.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        match &self.kind {
            Kind::Object(m) => m.iter().position(|(k, _)| k == name),
            Kind::Array(a) => name.parse::<usize>().ok().filter(|i| *i < a.len()),
            _ => None,
        }
    }
}

/// Write `s` as a JSON string literal, quotes and all.
///
/// Only what JSON has no other way of holding is escaped: the quote, the
/// backslash, and the control characters, which get their short names where
/// they have one and `\u00XX` where they do not. Everything else is left as
/// the UTF-8 it already is, so a file whose strings hold accented letters or
/// emoji keeps holding them after an edit rather than growing a screenful of
/// escapes nobody asked for.
pub fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The text to write in place of a scalar value of `shape`, for the `text` a
/// reader typed. The shape is the one the file already has: a member that
/// holds a string goes on holding a string, so `true` typed into one is the
/// four-letter word rather than a boolean.
///
/// Objects and arrays are not scalars and have no answer here; the caller
/// turns `None` into whatever it says about a value too big to retype.
pub fn scalar_literal(shape: Shape, text: &str, msgs: &ScalarMsgs) -> Option<Result<String, String>> {
    Some(match shape {
        Shape::Text => Ok(quote(text)),
        // Written as typed when it parses, so an integer stays an integer and
        // `1e6` stays `1e6`: the file said what it said, and an edit that
        // reformatted the neighbouring digits would be an edit nobody made.
        Shape::Number => {
            let t = text.trim();
            if is_number(t.as_bytes()) {
                Ok(t.to_string())
            } else {
                Err(msgs.number.to_string())
            }
        }
        Shape::Bool => match text.trim() {
            "true" => Ok("true".to_string()),
            "false" => Ok("false".to_string()),
            _ => Err(msgs.bool.to_string()),
        },
        Shape::Null => match text.trim() {
            "null" => Ok("null".to_string()),
            _ => Err(msgs.null.to_string()),
        },
        Shape::Doc | Shape::Object | Shape::Array => return None,
    })
}

/// Whether `b` is a JSON number and nothing else, to the letter of the
/// grammar: an optional minus, then either a single zero or digits that do not
/// begin with one, then an optional fraction of at least one digit, then an
/// optional exponent of at least one digit. This is stricter than the reader,
/// which takes what a file gives it; what goes back into a file is written the
/// way the grammar says.
fn is_number(b: &[u8]) -> bool {
    let mut at = 0;
    let digits = |at: &mut usize| {
        let from = *at;
        while b.get(*at).is_some_and(u8::is_ascii_digit) {
            *at += 1;
        }
        *at > from
    };
    if b.get(at) == Some(&b'-') {
        at += 1;
    }
    match b.get(at) {
        Some(b'0') => at += 1,
        Some(c) if c.is_ascii_digit() => {
            digits(&mut at);
        }
        _ => return false,
    }
    if b.get(at) == Some(&b'.') {
        at += 1;
        if !digits(&mut at) {
            return false;
        }
    }
    if matches!(b.get(at), Some(b'e' | b'E')) {
        at += 1;
        if matches!(b.get(at), Some(b'+' | b'-')) {
            at += 1;
        }
        if !digits(&mut at) {
            return false;
        }
    }
    at == b.len()
}

/// What to say when the text does not fit the shape. The wording belongs with
/// the rest of the editor's, so it is passed in rather than written here.
pub struct ScalarMsgs {
    pub number: &'static str,
    pub bool: &'static str,
    pub null: &'static str,
}

/// How deep one value may sit inside another. Deeper than this is beyond
/// anything a file format writes, and following it would run the stack out.
const MAX_DEPTH: u32 = 64;

/// Why a text did not read as JSON, and at which byte of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsonError {
    /// The text is not JSON. `said` is what is wrong, up to where it says
    /// where, and `found` is what the text has there, where that is worth
    /// saying: `expected a value`, 12, `found 'P'`.
    Syntax { said: String, at: usize, found: Option<char> },
    /// A value starts more than [`JsonError::MAX_DEPTH`] levels deep. The text
    /// may well be JSON; this reader stops there rather than run the stack
    /// out.
    TooDeep { at: usize },
}

impl JsonError {
    /// The most levels one value may sit inside others.
    pub const MAX_DEPTH: u32 = MAX_DEPTH;

    /// What is wrong, with `place` writing where: a caller that knows where in
    /// the file the text sits gives the address, and [`Display`] gives the
    /// byte of the text.
    ///
    /// [`Display`]: std::fmt::Display
    pub fn worded(&self, place: impl Fn(usize) -> String) -> String {
        match self {
            JsonError::Syntax { said, at, found: Some(c) } => format!("{said} at {}, found {c:?}", place(*at)),
            JsonError::Syntax { said, at, found: None } => format!("{said} at {}", place(*at)),
            JsonError::TooDeep { at } => format!("too deeply nested to read as JSON: more than {MAX_DEPTH} levels at {}", place(*at)),
        }
    }
}

impl std::fmt::Display for JsonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.worded(|at| format!("byte {at}")))
    }
}

impl std::error::Error for JsonError {}

impl From<JsonError> for String {
    fn from(e: JsonError) -> String {
        e.to_string()
    }
}

/// Read one JSON value from `text`, which may be followed by whitespace and
/// nothing else. The error says what was expected and where.
///
/// `NaN`, `Infinity` and `-Infinity` are read as the floats they name.
/// Standard JSON has no way to write them, but Python's `json` module writes
/// them by default, and so pandas metadata in a Parquet footer holds them
/// wherever a value or a column name is NaN.
pub fn parse(text: &[u8]) -> Result<Val, JsonError> {
    parse_with(text, false)
}

/// The same, with comments allowed wherever JSON allows whitespace: `//` to
/// the end of the line, and `/*` to `*/`. JSON has no comments, so this is
/// only for a format whose files are known to have them, and only after
/// [`parse`] has refused the text. A comment is no value of its own and is
/// dropped from the result: after a member's value it is in the bytes between
/// that member and the next one, as the comma is.
pub fn parse_with_comments(text: &[u8]) -> Result<Val, JsonError> {
    parse_with(text, true)
}

/// [`parse`], then [`parse_with_comments`] when that refuses the text and
/// `comments` allows it. The error is the second one's: the two say the same
/// of a text with no comments in it.
pub fn parse_allowing(text: &[u8], comments: bool) -> Result<Val, JsonError> {
    match parse(text) {
        Err(_) if comments => parse_with_comments(text),
        other => other,
    }
}

/// `text` from its first byte that is not whitespace or in a comment. A `/*`
/// with no `*/` is not a comment, and is where this stops.
pub fn past_spaces_and_comments(text: &[u8]) -> &[u8] {
    let mut p = Parser { b: text, at: 0, comments: true };
    p.spaces();
    &text[p.at..]
}

fn parse_with(text: &[u8], comments: bool) -> Result<Val, JsonError> {
    let mut p = Parser { b: text, at: 0, comments };
    let v = p.value(0)?;
    p.spaces();
    if p.at < p.b.len() {
        return Err(p.wrong("nothing after the end of the value"));
    }
    Ok(v)
}

struct Parser<'a> {
    b: &'a [u8],
    at: usize,
    /// Whether a comment is read past wherever whitespace is.
    comments: bool,
}

impl Parser<'_> {
    fn wrong(&self, want: &str) -> JsonError {
        match self.b.get(self.at) {
            Some(c) => JsonError::Syntax { said: format!("expected {want}"), at: self.at, found: Some(*c as char) },
            None => JsonError::Syntax { said: format!("expected {want}, and the text ends"), at: self.at, found: None },
        }
    }

    /// Something at byte `at` that reads as what it should be and is not one.
    fn bad(&self, said: String, at: usize) -> JsonError {
        JsonError::Syntax { said, at, found: None }
    }

    fn spaces(&mut self) {
        loop {
            while matches!(self.b.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
                self.at += 1;
            }
            if !self.comments || !self.comment() {
                return;
            }
        }
    }

    /// Read past the comment that starts here, if one does. One that starts
    /// with `/*` and never ends is left where it is, so that what wanted a
    /// value or a comma there says so.
    fn comment(&mut self) -> bool {
        let rest = &self.b[self.at..];
        let len = if rest.starts_with(b"//") {
            rest.iter().position(|b| matches!(b, b'\n' | b'\r')).unwrap_or(rest.len())
        } else if rest.starts_with(b"/*") {
            match rest[2..].windows(2).position(|w| w == b"*/") {
                Some(i) => i + 4,
                None => return false,
            }
        } else {
            return false;
        };
        self.at += len;
        true
    }

    fn eat(&mut self, c: u8) -> bool {
        if self.b.get(self.at) == Some(&c) {
            self.at += 1;
            return true;
        }
        false
    }

    fn value(&mut self, depth: u32) -> Result<Val, JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::TooDeep { at: self.at });
        }
        self.spaces();
        let start = self.at;
        let kind = match self.b.get(self.at) {
            Some(b'{') => self.object(depth)?,
            Some(b'[') => self.array(depth)?,
            Some(b'"') => Kind::Text(self.string()?),
            Some(b't') => self.word(b"true", Kind::Bool(true))?,
            Some(b'f') => self.word(b"false", Kind::Bool(false))?,
            Some(b'n') => self.word(b"null", Kind::Null)?,
            Some(b'N') => self.word(b"NaN", Kind::Float(f64::NAN))?,
            Some(b'I') => self.word(b"Infinity", Kind::Float(f64::INFINITY))?,
            Some(b'-') if self.b[self.at..].starts_with(b"-Infinity") => self.word(b"-Infinity", Kind::Float(f64::NEG_INFINITY))?,
            _ => self.number()?,
        };
        Ok(Val { kind, start, end: self.at, outer_start: start })
    }

    fn word(&mut self, want: &[u8], kind: Kind) -> Result<Kind, JsonError> {
        if self.b[self.at..].starts_with(want) {
            self.at += want.len();
            return Ok(kind);
        }
        Err(self.wrong(&String::from_utf8_lossy(want)))
    }

    fn object(&mut self, depth: u32) -> Result<Kind, JsonError> {
        self.at += 1; // {
        let mut members = Vec::new();
        self.spaces();
        if self.eat(b'}') {
            return Ok(Kind::Object(members));
        }
        loop {
            self.spaces();
            let at_key = self.at;
            let key = self.string()?;
            self.spaces();
            if !self.eat(b':') {
                return Err(self.wrong("a colon after the key"));
            }
            let mut val = self.value(depth + 1)?;
            // The member starts at its key, not at its value: everything from
            // the quote onwards is this member and nobody else's.
            val.outer_start = at_key;
            members.push((key, val));
            self.spaces();
            if self.eat(b',') {
                continue;
            }
            if self.eat(b'}') {
                return Ok(Kind::Object(members));
            }
            return Err(self.wrong("a comma or the end of the object"));
        }
    }

    fn array(&mut self, depth: u32) -> Result<Kind, JsonError> {
        self.at += 1; // [
        let mut items = Vec::new();
        self.spaces();
        if self.eat(b']') {
            return Ok(Kind::Array(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.spaces();
            if self.eat(b',') {
                continue;
            }
            if self.eat(b']') {
                return Ok(Kind::Array(items));
            }
            return Err(self.wrong("a comma or the end of the array"));
        }
    }

    fn string(&mut self) -> Result<String, JsonError> {
        if !self.eat(b'"') {
            return Err(self.wrong("a string"));
        }
        // Gathered as bytes: what the file holds is UTF-8, and an escape is
        // written back as the UTF-8 of the character it stands for.
        let mut out: Vec<u8> = Vec::new();
        loop {
            let Some(&c) = self.b.get(self.at) else {
                return Err(self.wrong("the end of the string"));
            };
            self.at += 1;
            match c {
                b'"' => return Ok(String::from_utf8_lossy(&out).into_owned()),
                b'\\' => {
                    let Some(&e) = self.b.get(self.at) else {
                        return Err(self.wrong("what the backslash escapes"));
                    };
                    self.at += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let ch = self.escape()?;
                            out.extend_from_slice(ch.encode_utf8(&mut [0u8; 4]).as_bytes());
                        }
                        _ => return Err(self.bad(format!("\\{} is not an escape,", e as char), self.at - 1)),
                    }
                }
                _ => out.push(c),
            }
        }
    }

    /// The four hex digits after a `\u`, and the low half of a surrogate pair
    /// when this is the high half.
    fn escape(&mut self) -> Result<char, JsonError> {
        let n = self.hex4()?;
        if !(0xd800..0xdc00).contains(&n) {
            return char::from_u32(n).ok_or_else(|| self.bad(format!("\\u{n:04x} is not a character,"), self.at - 4));
        }
        if !(self.eat(b'\\') && self.eat(b'u')) {
            return Err(self.wrong("the second half of a surrogate pair"));
        }
        let low = self.hex4()?;
        if !(0xdc00..0xe000).contains(&low) {
            return Err(self.bad(format!("\\u{low:04x} is not the second half of a surrogate pair,"), self.at - 4));
        }
        let c = 0x10000 + ((n - 0xd800) << 10) + (low - 0xdc00);
        char::from_u32(c).ok_or_else(|| self.bad(format!("\\u{n:04x}\\u{low:04x} is not a character,"), self.at - 10))
    }

    fn hex4(&mut self) -> Result<u32, JsonError> {
        let Some(digits) = self.b.get(self.at..self.at + 4) else {
            return Err(self.wrong("four hex digits"));
        };
        let text = std::str::from_utf8(digits).map_err(|_| self.wrong("four hex digits"))?;
        let n = u32::from_str_radix(text, 16).map_err(|_| self.wrong("four hex digits"))?;
        self.at += 4;
        Ok(n)
    }

    fn number(&mut self) -> Result<Kind, JsonError> {
        let start = self.at;
        let mut float = false;
        if matches!(self.b.get(self.at), Some(b'-' | b'+')) {
            self.at += 1;
        }
        while let Some(&c) = self.b.get(self.at) {
            match c {
                b'0'..=b'9' => {}
                b'.' | b'e' | b'E' => float = true,
                b'-' | b'+' if matches!(self.b[self.at - 1], b'e' | b'E') => {}
                _ => break,
            }
            self.at += 1;
        }
        if self.at == start {
            return Err(self.wrong("a value"));
        }
        let text = std::str::from_utf8(&self.b[start..self.at]).map_err(|_| self.wrong("a number"))?;
        if !float {
            if let Ok(v) = text.parse::<i128>() {
                return Ok(Kind::Int(v));
            }
        }
        // Too many digits for an integer, or written with a point or an
        // exponent. Either way what it is worth is a float.
        match text.parse::<f64>() {
            Ok(v) => Ok(Kind::Float(v)),
            Err(_) => Err(self.bad(format!("{text} is not a number,"), start)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn val(text: &str) -> Val {
        parse(text.as_bytes()).expect("parses")
    }

    #[test]
    fn a_value_knows_where_its_text_sits() {
        let v = val(r#"{"a": 1, "b": [2, 30]}"#);
        assert_eq!((v.start, v.end), (0, 22));
        let a = v.child(0).expect("first member");
        assert_eq!((a.start, a.end, &a.kind), (6, 7, &Kind::Int(1)));
        let b = v.child(1).expect("second member");
        assert_eq!((b.start, b.end), (14, 21));
        assert_eq!(b.child(1).expect("second element").start, 18);
    }

    #[test]
    fn members_keep_the_order_they_were_written_in() {
        let v = val(r#"{"z": 1, "a": 2}"#);
        let names: Vec<_> = v.children().into_iter().map(|(k, _)| k).collect();
        assert_eq!(names, ["z", "a"]);
        assert_eq!(v.index_of("a"), Some(1));
    }

    #[test]
    fn an_element_is_named_by_its_index() {
        let v = val("[10, 20]");
        assert_eq!(v.index_of("1"), Some(1));
        assert_eq!(v.index_of("2"), None);
        assert_eq!(v.children().into_iter().map(|(k, _)| k).collect::<Vec<_>>(), ["0", "1"]);
    }

    #[test]
    fn a_whole_number_stays_whole() {
        // 20 GB of weights, which is past what a float holds exactly.
        assert_eq!(val("20430698424").kind, Kind::Int(20430698424));
        assert_eq!(val("-3").kind, Kind::Int(-3));
        assert_eq!(val("1.5").kind, Kind::Float(1.5));
        assert_eq!(val("2e3").kind, Kind::Float(2000.0));
    }

    #[test]
    fn text_comes_back_with_its_escapes_undone() {
        assert_eq!(val(r#""a\"b\nA""#).kind, Kind::Text("a\"b\nA".into()));
        assert_eq!(val(r#""😀""#).kind, Kind::Text("\u{1f600}".into()));
    }

    #[test]
    fn utf8_in_the_file_survives_the_trip() {
        assert_eq!(val("\"h\u{e9}llo\"").kind, Kind::Text("h\u{e9}llo".into()));
    }

    #[test]
    fn the_empty_object_and_array_hold_nothing() {
        assert_eq!(val("{}").child_count(), 0);
        assert_eq!(val("[]").child_count(), 0);
    }

    #[test]
    fn what_went_wrong_says_where() {
        let e = parse(br#"{"a": }"#).expect_err("no value").to_string();
        assert!(e.contains("byte 6"), "{e}");
        let e = parse(br#"{"a": 1"#).expect_err("no end").to_string();
        assert!(e.contains("comma"), "{e}");
        let e = parse(br#"{"a": 1} tail"#).expect_err("trailing");
        assert!(matches!(e, JsonError::Syntax { ref said, at: 9, .. } if said.contains("nothing after")), "{e}");
    }

    /// What Python's `json` module writes for NaN and the infinities, which
    /// pandas metadata in a Parquet footer holds wherever a value is NaN.
    #[test]
    fn nan_and_the_infinities_read_as_floats() {
        let v = val(r#"{"fill": NaN, "up": Infinity, "down": -Infinity, "n": -1}"#);
        let Kind::Object(members) = &v.kind else { panic!("{v:?}") };
        let floats: Vec<f64> = members
            .iter()
            .filter_map(|(_, m)| match m.kind {
                Kind::Float(f) => Some(f),
                _ => None,
            })
            .collect();
        assert!(floats[0].is_nan());
        assert_eq!(floats[1..], [f64::INFINITY, f64::NEG_INFINITY]);
        assert!(matches!(members[3].1.kind, Kind::Int(-1)));
        assert!(parse(b"-Inf").is_err());
        assert!(parse(b"nan").is_err());
    }

    #[test]
    fn a_member_begins_at_its_key_and_an_element_at_itself() {
        let text = r#"{ "a": 1, "b": [2, 3] }"#;
        let v = parse(text.as_bytes()).unwrap();
        // The value of "a" is the 1; the member is everything from its quote.
        assert_eq!(v.child(0).unwrap().start, text.find('1').unwrap());
        assert_eq!(v.child_outer_start(0), Some(text.find("\"a\"").unwrap()));
        assert_eq!(v.child_outer_start(1), Some(text.find("\"b\"").unwrap()));
        // An element of an array has no key, so it begins where it begins.
        let arr = v.child(1).unwrap();
        assert_eq!(arr.child_outer_start(0), Some(arr.child(0).unwrap().start));
        assert_eq!(arr.child_outer_start(1), Some(arr.child(1).unwrap().start));
    }

    #[test]
    fn a_quoted_string_reads_back_as_itself() {
        for s in ["", "plain", "a \"quote\"", "back\\slash", "line\nbreak\ttab", "bell\u{7}", "caf\u{e9} \u{1f600}"] {
            let text = quote(s);
            assert_eq!(parse(text.as_bytes()).unwrap().kind, Kind::Text(s.to_string()), "{s:?}");
        }
        // Letters outside ASCII stay the bytes they are rather than becoming
        // escapes, so a file keeps reading the way it read.
        assert_eq!(quote("caf\u{e9}"), "\"caf\u{e9}\"");
        assert_eq!(quote("\u{1}"), "\"\\u0001\"");
    }

    #[test]
    fn a_scalar_is_written_as_the_shape_it_already_is() {
        let msgs = ScalarMsgs { number: "num", bool: "bool", null: "null" };
        let lit = |shape, text| scalar_literal(shape, text, &msgs).unwrap();
        assert_eq!(lit(Shape::Text, "true"), Ok("\"true\"".into()));
        assert_eq!(lit(Shape::Number, " 12 "), Ok("12".into()));
        assert_eq!(lit(Shape::Number, "1e6"), Ok("1e6".into()));
        assert_eq!(lit(Shape::Number, "05"), Err("num".into()));
        assert_eq!(lit(Shape::Bool, "false"), Ok("false".into()));
        assert_eq!(lit(Shape::Bool, "False"), Err("bool".into()));
        assert_eq!(lit(Shape::Null, "null"), Ok("null".into()));
        // What holds other values is edited by those values, not as text.
        assert!(scalar_literal(Shape::Object, "{}", &msgs).is_none());
        assert!(scalar_literal(Shape::Array, "[]", &msgs).is_none());
        assert!(scalar_literal(Shape::Doc, "{}", &msgs).is_none());
    }

    /// `//` to the end of the line and `/* */` are read past between tokens.
    /// Quotes, braces and commas inside a comment are part of the comment, and
    /// `//` inside a string is part of the string.
    #[test]
    fn comments_are_read_past_only_when_asked_for() {
        let text = "// first {\n{ /* \"a\": 0, */ \"a\" // \"}\n : /**/ \"http://x/*\" // it's, }\r\n, // ]\n \"b\": [1 /*,*/, 2 // ]\n]}// last";
        assert!(parse(text.as_bytes()).is_err());
        let v = parse_with_comments(text.as_bytes()).unwrap();
        assert_eq!(v, parse_allowing(text.as_bytes(), true).unwrap());
        assert!(parse_allowing(text.as_bytes(), false).is_err());
        assert_eq!(v.child_count(), 2);
        let a = v.child(0).unwrap();
        assert_eq!(a.kind, Kind::Text("http://x/*".into()));
        assert_eq!(&text[a.start..a.end], "\"http://x/*\"");
        assert!(text[a.outer_start..].starts_with("\"a\" //"));
        assert_eq!(v.child(1).unwrap().child_count(), 2);
        // Text with no comments in it reads the same either way.
        for plain in ["{\"a\": [1, 2]}", " [] ", "7"] {
            assert_eq!(parse(plain.as_bytes()), parse_with_comments(plain.as_bytes()));
        }
    }

    /// Everything else that is not JSON is still refused: a comment that does
    /// not end, one slash, a comma before the closing brace, and a comment in
    /// place of a value.
    #[test]
    fn a_comment_does_not_excuse_other_mistakes() {
        for bad in ["{\"a\": 1 /* }", "{\"a\": 1 / }", "{\"a\": 1, // x\n}", "{\"a\": // 1\n}", "{\"a\": 1 # x\n}", "// {}", "/*/ {}"] {
            assert!(parse_with_comments(bad.as_bytes()).is_err(), "{bad}");
        }
        let e = parse_allowing(b"{\"a\": 1, // x\n}", true).unwrap_err();
        assert!(e.to_string().contains("byte 14"), "{e}");
        assert_eq!(past_spaces_and_comments(b" // x\n /* { */\t{}"), b"{}");
        assert_eq!(past_spaces_and_comments(b"/* {}"), b"/* {}");
    }

    #[test]
    fn nesting_stops_before_the_stack_does() {
        let deep = "[".repeat(500) + &"]".repeat(500);
        let e = parse(deep.as_bytes()).expect_err("too deep");
        assert_eq!(e, JsonError::TooDeep { at: 65 });
        assert!(e.to_string().contains("nested"), "{e}");
    }
}
