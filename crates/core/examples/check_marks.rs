//! List every checksum a collection of files declares, whether its field is
//! marked, and what taking the sum says. For comparing two builds: run it with
//! each and diff the output.
//!
//! `cargo run --example check_marks -- <dir or file>...`
//!
//! Each file is read as the template it sniffs as. Every field is asked for
//! once, which opens the streams inside the file, and every field that has a
//! check or a mark is then asked for again, since a mark over a stream's
//! contents is there only once the stream is open. A stream whose bytes were
//! recognised is read again as the file it holds, down to three deep.
//!
//! One line a field: the file, the template of each reading down to the field,
//! the names down to it, the space it is in, the algorithm, the mark after the
//! first time of asking and after the second, and the verdict.

use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, NodeInfo, Tier};
use qubero_core::formats;
use qubero_core::source::{MemSource, Source};

/// How much of one reading is walked: the children of a list of records, of a
/// list of plain values, the fields in all, and the streams opened from it.
const RECORDS: u64 = 3000;
const VALUES: u64 = 64;
const FIELDS: usize = 150_000;
const STREAMS: usize = 150;
/// The longest run a sum is taken over here.
const LONGEST: u64 = 16 << 20;

fn main() {
    let mut files = Vec::new();
    for root in std::env::args().skip(1) {
        collect(Path::new(&root), &mut files);
    }
    files.sort();
    for path in files {
        let Ok(bytes) = std::fs::read(&path) else { continue };
        let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
        let tail = &bytes[bytes.len().saturating_sub(formats::SNIFF_TAIL_WINDOW)..];
        let Some(name) = formats::sniff_ends(head, tail, bytes.len() as u64) else { continue };
        let Some(template) = formats::template(name) else { continue };
        let name = name.to_string();
        let started = std::time::Instant::now();
        let file = path.display().to_string();
        let done = std::panic::catch_unwind(AssertUnwindSafe(|| {
            let mut ev = Evaluator::new(template);
            ev.set_doc_name(path.file_name().and_then(|n| n.to_str()));
            reading(&mut ev, &Document::new(MemSource(bytes)), &format!("{file}\t{name}"), 0);
        }));
        if done.is_err() {
            println!("{file}\t{name}\tPANICKED");
        }
        eprintln!("{:.1}\t{file}", started.elapsed().as_secs_f64());
    }
}

fn collect(root: &Path, out: &mut Vec<PathBuf>) {
    if root.is_file() {
        out.push(root.to_path_buf());
        return;
    }
    let Ok(dir) = std::fs::read_dir(root) else { return };
    for entry in dir.flatten() {
        let path = entry.path();
        let hidden = path.file_name().is_some_and(|n| n.to_string_lossy().starts_with(".st"));
        if !hidden && !path.is_symlink() {
            collect(&path, out);
        }
    }
}

fn mark(n: &NodeInfo) -> String {
    match &n.problem {
        Some(p) if p.tier == Tier::Invalid => p.text.clone(),
        _ => "-".into(),
    }
}

fn reading<S: Source>(ev: &mut Evaluator, doc: &Document<S>, label: &str, depth: usize) {
    // A field to visit, its names, and whether it is a plain value of a list.
    let mut stack: Vec<(Vec<usize>, String)> = vec![(Vec::new(), String::new())];
    let mut found: Vec<(Vec<usize>, String, String, u32)> = Vec::new();
    let mut streams: Vec<(Vec<usize>, String)> = Vec::new();
    let mut seen = 0;
    while let Some((path, names)) = stack.pop() {
        seen += 1;
        if seen > FIELDS {
            break;
        }
        let Ok(n) = ev.node(doc, &path) else { continue };
        let invalid = mark(&n);
        if invalid != "-" || matches!(ev.check_of(doc, &path), Ok(Some(_))) {
            found.push((path.clone(), names.clone(), invalid, n.space));
        }
        if n.space_root && !path.is_empty() && streams.len() < STREAMS {
            streams.push((path[..path.len() - 1].to_vec(), names.clone()));
        }
        if n.child_count == 0 {
            continue;
        }
        let first = ev.node(doc, &[&path[..], &[0]].concat());
        let plain = first.as_ref().is_ok_and(|f| f.name.starts_with('[') && f.child_count == 0);
        let most = if plain { VALUES } else { RECORDS };
        for i in (0..n.child_count.min(most)).rev() {
            let kid = [&path[..], &[i as usize]].concat();
            let name = if names.is_empty() { format!("{i}") } else { format!("{names}.{i}") };
            stack.push((kid, name));
        }
    }
    for (path, names, first, space) in found {
        let Ok(n) = ev.node(doc, &path) else { continue };
        let (algorithm, verdict) = match ev.check_of(doc, &path) {
            Ok(None) => ("-", "-".to_string()),
            Ok(Some(c)) if c.covered_bytes > LONGEST => (c.algorithm, "too long".into()),
            Ok(Some(c)) => {
                let verdict = match ev.run_check(doc, &path) {
                    Ok(Some(v)) if v.ok => "ok".to_string(),
                    Ok(Some(v)) => format!("MISMATCH computed {} stored {}", v.computed, v.stored),
                    Ok(None) => "none".into(),
                    Err(e) => format!("refused: {e:?}"),
                };
                (c.algorithm, verdict)
            }
            Err(e) => ("?", format!("{e:?}")),
        };
        println!("{label}\t{names} {}\tspace {}\t{algorithm}\t{first}\t{}\t{verdict}", n.name, u32::from(space != 0), mark(&n));
    }
    if depth == 3 {
        return;
    }
    for (path, names) in streams {
        let Ok(Some(id)) = ev.open_space(doc, 0, &path) else { continue };
        let Some(space) = ev.space_mut(id) else { continue };
        let inner = format!("{label} > {}@{names}", space.template);
        if let Some((ev, doc)) = space.reading() {
            reading(ev, doc, &inner, depth + 1);
        }
    }
}
