//! The rows of a Parquet column whose rows are lists, put back together from
//! the page's levels.
//!
//! Parquet stores a column's values one after another with nothing between
//! rows. Where a row can hold a list, two small numbers stored for every entry
//! say how the values divide up:
//!
//! - The *repetition level* is 0 for the first entry of a row, and otherwise
//!   says which of the lists the entry is in it goes on with: 1 for another
//!   element of the outermost list, 2 for the list inside that, and so on.
//! - The *definition level* counts how much of the path down to the value is
//!   there. At its maximum there is a value. Below it there is none, and how
//!   far below says whether what is missing is the value, a list's elements, or
//!   the list.
//!
//! So `[[1, 2], [3]]` and `[[1], [2, 3]]` store the same three values and
//! differ only in the repetition levels, and an empty list is told from a null
//! one by the definition level.
//!
//! A row that is an array of two or more dimensions is stored as one flat
//! list, and only the writer's own metadata says how it divides. See
//! `SHAPE_KEY` in [`super::parquet`].

/// How many rows a panel is given.
pub const ROWS_SHOWN: usize = 8;

/// How many entries of a page those rows have between them at most. Whole rows
/// only, except that the first row is cut here when it is longer.
pub const ENTRIES_SHOWN: usize = 128;

/// Where the rows of a page start and end, and how many of them to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rows {
    /// How many rows the page has entries of.
    pub total: u64,
    /// Whether the first of them began in an earlier page, which a v1 page
    /// allows.
    pub first_continues: bool,
    /// How many values the shown rows need: the page's first this many.
    pub values: usize,
    shown: Vec<Row>,
}

/// One shown row, as a range of the page's entries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Row {
    from: usize,
    to: usize,
    /// How many entries of the row are left out after `to`.
    left: usize,
    /// Whether the row began in an earlier page.
    continued: bool,
}

/// What an entry comes to, or a list of them.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Item {
    /// The value at this place among the page's values.
    Value(usize),
    Null,
    List(Vec<Item>),
}

/// Find the rows in a page's levels.
///
/// `max_definition` is the definition level at which there is a value.
pub fn find(repetition: &[u64], definition: &[u64], max_definition: u32) -> Rows {
    let n = repetition.len().min(definition.len());
    let mut rows = Rows { total: 0, first_continues: n > 0 && repetition[0] != 0, values: 0, shown: Vec::new() };
    let (mut from, mut entries, mut full) = (0, 0, false);
    for i in 0..n {
        rows.total += u64::from(i == 0 || repetition[i] == 0);
        // The row ends at the start of the next one, or with the page.
        let to = i + 1;
        if full || (to < n && repetition[to] != 0) {
            continue;
        }
        let first = rows.shown.is_empty();
        let shown = if first { (to - from).min(ENTRIES_SHOWN) } else { to - from };
        if entries + shown > ENTRIES_SHOWN {
            full = true;
            continue;
        }
        rows.shown.push(Row { from, to: from + shown, left: to - from - shown, continued: repetition[from] != 0 });
        entries += shown;
        full = rows.shown.len() == ROWS_SHOWN;
        from = to;
    }
    let end = rows.shown.last().map_or(0, |r| r.to);
    rows.values = definition[..end].iter().filter(|d| **d == u64::from(max_definition)).count();
    rows
}

impl Rows {
    /// The shown rows as text, `[1.5, null, 3]`, a nested list's elements on
    /// lines of their own.
    ///
    /// `repeated_at` has the definition level reached at each list on the path
    /// to the value, outermost first. `values` are the page's first values.
    /// `shape` is what the file gives for the arrays in the column, or empty; it
    /// is used for a row that has as many entries as it says.
    pub fn text(&self, repetition: &[u64], definition: &[u64], max_definition: u32, repeated_at: &[u32], values: &[String], shape: &[usize]) -> Vec<String> {
        let mut next = 0usize;
        let mut out = Vec::with_capacity(self.shown.len());
        for row in &self.shown {
            let mut item = None;
            for i in row.from..row.to {
                let d = definition[i];
                let value = d == u64::from(max_definition);
                let made = |level: usize| entry(level, d, value.then_some(next), repeated_at);
                match &mut item {
                    None => item = Some(made(0)),
                    Some(item) => extend(item, (repetition[i] as usize).min(repeated_at.len()), made),
                }
                next += usize::from(value);
            }
            let mut item = item.unwrap_or(Item::Null);
            let whole = row.to - row.from + row.left;
            if repeated_at.len() == 1 && shape.len() > 1 && !row.continued && shape.iter().try_fold(1usize, |n, d| n.checked_mul(*d)) == Some(whole) {
                if let Item::List(items) = item {
                    item = shaped(items, shape);
                }
            }
            let mut said = String::new();
            write(&item, 0, values, Columns::of(&item, values), &mut said);
            if row.continued {
                said = said.replacen('[', "[\u{2026} ", 1);
            }
            if row.left > 0 {
                let at = said.trim_end_matches(']').len();
                said.insert_str(at, &format!(", \u{2026} {} more", crate::eval::grouped(row.left as u64)));
            }
            out.push(said);
        }
        out
    }
}

/// What a new entry comes to at `level`, where 0 is the whole row and each list
/// on the way down is one more.
fn entry(level: usize, definition: u64, value: Option<usize>, repeated_at: &[u32]) -> Item {
    match repeated_at.get(level).map(|d| u64::from(*d)) {
        None => value.map_or(Item::Null, Item::Value),
        Some(there) if definition >= there => Item::List(vec![entry(level + 1, definition, value, repeated_at)]),
        // One short of an element: the list is there and has none.
        Some(there) if definition + 1 == there => Item::List(Vec::new()),
        Some(_) => Item::Null,
    }
}

/// Put another entry in the list `depth` lists down, 1 for the outermost,
/// always at the end. Levels that go on with a list that is not there are
/// damaged, and that entry is left out.
fn extend(item: &mut Item, depth: usize, made: impl Fn(usize) -> Item) {
    let mut at = item;
    for _ in 1..depth {
        let Item::List(items) = at else { return };
        let Some(last) = items.last_mut() else { return };
        at = last;
    }
    if let Item::List(items) = at {
        items.push(made(depth));
    }
}

/// A flat list as an array of the dimensions in `shape`, the last one varying
/// fastest, as numpy lays an array out in memory unless it is told otherwise.
fn shaped(items: Vec<Item>, shape: &[usize]) -> Item {
    let inner: usize = shape.iter().skip(1).product();
    if shape.len() < 2 || inner == 0 {
        return Item::List(items);
    }
    let mut out = Vec::new();
    let mut items = items.into_iter().peekable();
    while items.peek().is_some() {
        out.push(shaped(items.by_ref().take(inner).collect(), &shape[1..]));
    }
    Item::List(out)
}

/// How much room the numbers of a nested list take before the decimal point and
/// from it on, so that each column of an array has its points under one another.
/// Nothing for a flat list, which is one line, and for values that are not
/// numbers.
#[derive(Debug, Clone, Copy, Default)]
struct Columns {
    before: usize,
    after: usize,
}

impl Columns {
    fn of(item: &Item, values: &[String]) -> Columns {
        fn widen(item: &Item, values: &[String], all: &mut Columns) -> bool {
            match item {
                Item::Null => true,
                Item::Value(i) => values.get(*i).is_some_and(|v| {
                    let (before, after) = around_point(v);
                    *all = Columns { before: all.before.max(before), after: all.after.max(after) };
                    v.parse::<f64>().is_ok()
                }),
                Item::List(items) => items.iter().all(|i| widen(i, values, all)),
            }
        }
        let mut all = Columns::default();
        let nested = matches!(item, Item::List(items) if items.iter().any(|i| matches!(i, Item::List(_))));
        if nested && widen(item, values, &mut all) { all } else { Columns::default() }
    }

    fn write(self, said: &str, out: &mut String) {
        let (before, after) = around_point(said);
        out.extend(std::iter::repeat_n(' ', self.before.saturating_sub(before)));
        out.push_str(said);
        out.extend(std::iter::repeat_n(' ', self.after.saturating_sub(after)));
    }
}

/// How many characters a number has before its decimal point, and from it on.
fn around_point(said: &str) -> (usize, usize) {
    let before = said.find('.').unwrap_or(said.len());
    (before, said.len() - before)
}

fn write(item: &Item, indent: usize, values: &[String], columns: Columns, out: &mut String) {
    match item {
        Item::Null => columns.write("null", out),
        Item::Value(i) => columns.write(values.get(*i).map_or("\u{2026}", |v| v), out),
        Item::List(items) => {
            // A list of lists has each on a line of its own, under the first.
            let nested = items.iter().any(|i| matches!(i, Item::List(_)));
            out.push('[');
            for (k, i) in items.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                    if nested {
                        out.push('\n');
                        out.extend(std::iter::repeat_n(' ', indent + 1));
                    } else {
                        out.push(' ');
                    }
                }
                write(i, indent + 1, values, columns, out);
            }
            out.push(']');
        }
    }
}

/// The dimensions in the text of a shape, `(3, 3)`, or nothing where it is not
/// one. A dimension of 0 is one: numpy has arrays with no elements.
pub fn shape_of(text: &str) -> Vec<usize> {
    let inside = text.trim().strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let Some(inside) = inside else { return Vec::new() };
    let dims: Option<Vec<usize>> = inside.split(',').map(str::trim).filter(|d| !d.is_empty()).map(|d| d.parse().ok()).collect();
    dims.unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(n: usize) -> Vec<String> {
        (0..n).map(|i| i.to_string()).collect()
    }

    /// The rows of a column with one list, optional as every list pyarrow
    /// writes is and with optional elements: the list is there at definition
    /// level 1, an element at 2, and its value at 3.
    fn one_list(repetition: &[u64], definition: &[u64], shape: &[usize]) -> (Rows, Vec<String>) {
        let rows = find(repetition, definition, 3);
        let text = rows.text(repetition, definition, 3, &[2], &values(rows.values), shape);
        (rows, text)
    }

    #[test]
    fn a_repetition_level_of_0_starts_a_row() {
        let (rows, text) = one_list(&[0, 1, 1, 0, 1], &[3; 5], &[]);
        assert_eq!((rows.total, rows.values), (2, 5));
        assert_eq!(text, ["[0, 1, 2]", "[3, 4]"]);
    }

    #[test]
    fn a_null_an_empty_list_and_a_null_element_are_told_apart() {
        // No value is stored for any of the three, so the values after them
        // are the ones that would move to the wrong row.
        let (rows, text) = one_list(&[0, 0, 0, 1, 1, 0], &[0, 1, 3, 2, 3, 3], &[]);
        assert_eq!((rows.total, rows.values), (4, 3));
        assert_eq!(text, ["null", "[]", "[0, null, 1]", "[2]"]);
    }

    #[test]
    fn a_list_of_lists_has_each_on_its_own_line() {
        // An optional list of optional lists of optional values.
        let (r, d) = ([0, 2, 1, 0, 1, 0], [5, 5, 5, 3, 5, 2]);
        let rows = find(&r, &d, 5);
        assert_eq!(rows.text(&r, &d, 5, &[2, 4], &values(4), &[]), ["[[0, 1],\n [2]]", "[[],\n [3]]", "[null]"]);
    }

    #[test]
    fn a_repeated_field_with_no_list_around_it_is_a_list() {
        // `repeated int32 x`: there is no null list, since nothing says so.
        let (r, d) = ([0, 0, 1], [0, 1, 1]);
        let rows = find(&r, &d, 1);
        assert_eq!(rows.text(&r, &d, 1, &[1], &values(2), &[]), ["[]", "[0, 1]"]);
    }

    #[test]
    fn a_shape_divides_a_flat_row_into_its_dimensions() {
        let r = [0, 1, 1, 1, 1, 1, 0, 1];
        let (_, text) = one_list(&r, &[3; 8], &[2, 3]);
        // The second row has two values, which is not two rows of three.
        assert_eq!(text, ["[[0, 1, 2],\n [3, 4, 5]]", "[6, 7]"]);
        let r = [0, 1, 1, 1, 1, 1, 1, 1];
        let (_, text) = one_list(&r, &[3; 8], &[2, 2, 2]);
        assert_eq!(text, ["[[[0, 1],\n  [2, 3]],\n [[4, 5],\n  [6, 7]]]"]);
    }

    #[test]
    fn an_array_of_numbers_has_its_decimal_points_under_one_another() {
        let values: Vec<String> = ["1.5", "-0.25", "10", "-3"].map(String::from).to_vec();
        let (r, d) = ([0, 1, 1, 1], [3; 4]);
        let rows = find(&r, &d, 3);
        assert_eq!(rows.text(&r, &d, 3, &[2], &values, &[2, 2]), ["[[ 1.5 , -0.25],\n [10   , -3   ]]"]);
        // A flat list is one line, with nothing under anything.
        assert_eq!(rows.text(&r, &d, 3, &[2], &values, &[]), ["[1.5, -0.25, 10, -3]"]);
        // Text is not lined up.
        let words: Vec<String> = ["\"a\"", "\"b.c\"", "\"\"", "\"d\""].map(String::from).to_vec();
        assert_eq!(rows.text(&r, &d, 3, &[2], &words, &[2, 2]), ["[[\"a\", \"b.c\"],\n [\"\", \"d\"]]"]);
    }

    #[test]
    fn a_long_first_row_is_cut_and_says_how_much_is_left() {
        let mut r = vec![1u64; 4096];
        r[0] = 0;
        let (rows, text) = one_list(&r, &vec![3; 4096], &[]);
        assert_eq!((rows.total, rows.values), (1, ENTRIES_SHOWN));
        assert!(text[0].starts_with("[0, 1, 2, ") && text[0].ends_with(", 127, \u{2026} 3,968 more]"), "{}", text[0]);
        // As an array it is cut in the middle of a line of it.
        let (_, text) = one_list(&r, &vec![3; 4096], &[64, 64]);
        assert!(text[0].starts_with("[[  0,   1, ") && text[0].ends_with(", 127, \u{2026} 3,968 more]]"), "{}", text[0]);
    }

    #[test]
    fn only_whole_rows_follow_the_first() {
        // Rows of fifty: two fit in the room there is, and the third does not.
        let r: Vec<u64> = (0..500).map(|i| u64::from(i % 50 != 0)).collect();
        let (rows, text) = one_list(&r, &vec![3; 500], &[]);
        assert_eq!((rows.total, rows.values, text.len()), (10, 100, 2));
        assert!(text[1].ends_with("99]"));
        // Short rows stop at the count of rows.
        let (rows, text) = one_list(&[0; 40], &[3; 40], &[]);
        assert_eq!((rows.total, rows.values, text.len()), (40, ROWS_SHOWN, ROWS_SHOWN));
    }

    #[test]
    fn a_row_begun_in_an_earlier_page_says_so() {
        let (rows, text) = one_list(&[1, 1, 0, 1], &[3; 4], &[]);
        assert_eq!((rows.total, rows.first_continues), (2, true));
        assert_eq!(text, ["[\u{2026} 0, 1]", "[2, 3]"]);
    }

    #[test]
    fn damaged_levels_leave_entries_out() {
        // The second entry goes on with a list the first says is null.
        let (_, text) = one_list(&[0, 1, 0], &[0, 3, 3], &[]);
        assert_eq!(text, ["null", "[1]"]);
        // Levels past the last list, and lists of levels of two lengths.
        let (_, text) = one_list(&[0, 7], &[3, 3, 3], &[]);
        assert_eq!(text, ["[0, 1]"]);
        assert_eq!(one_list(&[], &[], &[]).1, Vec::<String>::new());
    }

    #[test]
    fn a_shape_is_read_as_python_writes_a_tuple() {
        assert_eq!(shape_of("(3, 3)"), [3, 3]);
        assert_eq!(shape_of("(5,)"), [5]);
        assert_eq!(shape_of("(0, 2)"), [0, 2]);
        for text in ["", "3, 3", "(3, x)", "(-1, 3)", "(3 3)"] {
            assert_eq!(shape_of(text), Vec::<usize>::new(), "{text}");
        }
    }
}
