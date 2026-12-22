//! PRESTO files, read against what an independent reader makes of them.
//!
//! `tools/presto_reference.py` writes the reference: one fact a line, read
//! there with numpy from the layouts in PRESTO's C source, and read here
//! through a template. Its module doc lists the kinds of fact. The `bestprof`
//! facts are PRESTO's own: the text file `prepfold` wrote beside each `.pfd`.
//!
//! The files are the ones in the collection's `presto/` folder, against
//! `tests/fixtures/radio/presto.tsv`. Three larger `.pfd` files in PRESTO's
//! tests have many subbands, 1.1 to 2.3 MB each, and are not in the
//! collection. To check them, put them and their `.bestprof` files in a folder
//! with a `presto_reference.tsv` that the script wrote of them, and point
//! `QUBERO_PRESTO` at it. They are `Ter5_080912_DM242.30_PSR_1748-2446A`,
//! `Ter5_080912_short2bits_8.66ms_Cand` and `Ter5_080912_short2bits_PSR_1748-2446A`
//! in <https://github.com/scottransom/presto/tree/master/tests/prepfold/goodfolds>.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

use qubero_core::document::Document;
use qubero_core::eval::{Evaluator, Value};
use qubero_core::formats;
use qubero_core::source::MemSource;

/// One line of a reference: what kind of fact, where in the file, the value.
struct Fact {
    kind: String,
    at: String,
    value: String,
}

/// A reference, by file, in the order the files were written.
fn reference(text: &str) -> BTreeMap<String, Vec<Fact>> {
    let mut out: BTreeMap<String, Vec<Fact>> = BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#') && !l.is_empty()) {
        let [kind, file, at, value] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("bad line {line}") };
        out.entry(file.into()).or_default().push(Fact { kind: kind.into(), at: at.into(), value: value.into() });
    }
    out
}

/// A file open under a template.
struct Open {
    doc: Document<MemSource>,
    ev: Evaluator,
}

impl Open {
    /// Where the field at this path of names is: `topo.p1`, or `stats.[3].redchi`
    /// for a field of an element of a list.
    fn find(&mut self, name: &str) -> Vec<usize> {
        let mut at = Vec::new();
        for part in name.split('.') {
            if let Some(i) = part.strip_prefix('[').and_then(|p| p.strip_suffix(']')) {
                at.push(i.parse().unwrap());
                continue;
            }
            at = self.ev.child_named(&self.doc, &at, part).unwrap_or_else(|e| panic!("{name}: {e:?}")).unwrap_or_else(|| panic!("no {name}"));
        }
        at
    }
    fn value(&mut self, at: &[usize]) -> Value {
        self.ev.node(&self.doc, at).unwrap_or_else(|e| panic!("{at:?}: {e:?}")).value
    }
    fn children(&mut self, at: &[usize]) -> usize {
        self.ev.node(&self.doc, at).unwrap_or_else(|e| panic!("{at:?}: {e:?}")).child_count as usize
    }
    fn number(&mut self, at: &[usize]) -> f64 {
        match self.value(at) {
            Value::Float(v) => v,
            other => other.as_int().unwrap_or_else(|| panic!("{at:?}: {other:?}")) as f64,
        }
    }
    /// The number in the field of this name.
    fn named(&mut self, name: &str) -> f64 {
        let at = self.find(name);
        self.number(&at)
    }
    /// The text of a field: its own, or that of the `text` field inside it.
    fn text(&mut self, at: &[usize]) -> String {
        match self.value(at) {
            Value::Str(s) => s,
            Value::Composite { .. } => {
                let inner = self.ev.child_named(&self.doc, at, "text").unwrap().unwrap_or_else(|| panic!("{at:?} has no text"));
                self.text(&inner)
            }
            other => panic!("{at:?}: {other:?}"),
        }
    }
}

fn step(at: &[usize], i: usize) -> Vec<usize> {
    [at, &[i]].concat()
}

/// Whether two numbers are the same, NaN with NaN included. A sum is compared
/// to a part in 10^12, since the two sides add in a different order.
fn same(got: f64, want: f64) -> bool {
    got == want || (got.is_nan() && want.is_nan()) || (got - want).abs() <= 1e-12 * want.abs()
}

fn parse(text: &str) -> f64 {
    text.parse().unwrap_or_else(|_| panic!("{text} is not a number"))
}

/// Whether a number is the one a C program printed as `text`: within half of
/// the last digit, and for a number printed with few digits because the rest
/// were zeros, within a part in 10^5. Fifteen digits are close to all a double
/// has, so what reading `text` back rounds away is allowed for as well.
fn printed_as(got: f64, text: &str) -> bool {
    let (digits, exponent) = text.split_once('e').map_or((text, 0), |(d, e)| (d, e.parse::<i32>().unwrap()));
    let decimals = digits.split_once('.').map_or(0, |(_, d)| d.len() as i32);
    let want = parse(text);
    let half = 0.5 * 10f64.powi(exponent - decimals);
    (got - want).abs() <= half.min(1e-5 * want.abs()) + 2.0 * f64::EPSILON * want.abs()
}

/// The value of a line of the `.bestprof` file, worked out from the template,
/// or nothing where `prepfold` prints `N/A`.
fn from_pfd(f: &mut Open, label: &str) -> Option<f64> {
    let nsub = f.named("nsub") as usize;
    let npart = f.named("npart") as usize;
    // The statistics of the first subband of each part.
    let over_parts = |f: &mut Open, name: &str| -> f64 {
        (0..npart).map(|i| f.named(&format!("stats.[{}].{name}", i * nsub))).sum()
    };
    let present = |f: &mut Open, when: &str, name: &str, times: f64| (f.named(when) != 0.0).then(|| f.named(name) * times);
    match label {
        "Epoch_topo" => present(f, "tepoch", "tepoch", 1.0),
        "Epoch_bary" | "Epoch_bary (MJD)" => present(f, "bepoch", "bepoch", 1.0),
        "T_sample" => Some(f.named("dt")),
        "Data Folded" => Some(over_parts(f, "numdata")),
        "Data Avg" => Some(over_parts(f, "data_avg") / npart as f64),
        "Data StdDev" => Some((over_parts(f, "data_var") / npart as f64).sqrt()),
        "Profile Avg" => Some(over_parts(f, "prof_avg")),
        "Profile StdDev" => Some(over_parts(f, "prof_var").sqrt()),
        "Profile Bins" => Some(f.named("proflen")),
        "Best DM" => Some(f.named("bestdm")),
        "P_topo (ms)" => present(f, "tepoch", "topo.p1", 1000.0),
        "P'_topo (s/s)" => present(f, "tepoch", "topo.p2", 1.0),
        "P''_topo (s/s^2)" => present(f, "tepoch", "topo.p3", 1.0),
        "P_bary (ms)" => present(f, "bepoch", "bary.p1", 1000.0),
        "P'_bary (s/s)" => present(f, "bepoch", "bary.p2", 1.0),
        "P''_bary (s/s^2)" => present(f, "bepoch", "bary.p3", 1.0),
        "P_orb (s)" => present(f, "orb.p", "orb.p", 1.0),
        other => panic!("{other} is not a line this test knows"),
    }
}

/// Every fact about one file. Returns how many were checked.
fn check(f: &mut Open, facts: &[Fact], file: &str, wrong: &mut Vec<String>) -> usize {
    for fact in facts {
        let places: Vec<&str> = fact.at.split(',').collect();
        let index = |i: usize| -> usize { places[i].parse().unwrap_or_else(|_| panic!("{file} {}: not a number", fact.at)) };
        let want = fact.value.as_str();
        // What the template reads, and whether it is the reference's value.
        let (got, agrees) = match fact.kind.as_str() {
            "field" => {
                let at = f.find(&fact.at);
                match f.value(&at) {
                    Value::Float(_) => (f.number(&at).to_string(), same(f.number(&at), parse(want))),
                    Value::Str(_) | Value::Composite { .. } => (f.text(&at), f.text(&at) == want),
                    _ => (f.number(&at).to_string(), f.number(&at) == parse(want)),
                }
            }
            "count" => {
                let at = f.find(&fact.at);
                (f.children(&at).to_string(), f.children(&at).to_string() == want)
            }
            "value" => {
                let at = f.find(places[0]);
                let got = f.number(&step(&at, index(1)));
                (got.to_string(), got == parse(want))
            }
            "bin" | "profile" => {
                let (nsub, proflen) = (f.named("nsub") as usize, f.named("proflen") as usize);
                let run = f.find("profiles");
                let first = (index(0) * nsub + index(1)) * proflen;
                let got = match fact.kind.as_str() {
                    "bin" => f.number(&step(&run, first + index(2))),
                    _ => (first..first + proflen).map(|i| f.number(&step(&run, i))).sum(),
                };
                (got.to_string(), if fact.kind == "bin" { got == parse(want) } else { same(got, parse(want)) })
            }
            "stat" => {
                let record = format!("stats.[{}]", index(0) * f.named("nsub") as usize + index(1));
                // The record says which profile it is of.
                let place = (f.named(&format!("{record}.part")) as usize, f.named(&format!("{record}.subband")) as usize);
                let got = f.named(&format!("{record}.{}", places[2]));
                (format!("{got} of {place:?}"), same(got, parse(want)) && place == (index(0), index(1)))
            }
            "shape" => {
                let run = f.find(&fact.at);
                let shape = f.ev.table_shape(&f.doc, &run).unwrap().expect("a table");
                let got = format!("{},{}", shape.columns.unwrap_or(0), shape.groups.map_or(0, |g| g.count));
                let agrees = got == want;
                (got, agrees)
            }
            "bestprof" => match fact.at.as_str() {
                "Input file" | "Candidate" | "Telescope" => {
                    let at = f.find(match fact.at.as_str() {
                        "Input file" => "filenm",
                        "Candidate" => "candnm",
                        _ => "telescope",
                    });
                    (f.text(&at), f.text(&at) == want)
                }
                label => match from_pfd(f, label) {
                    None => ("N/A".into(), want == "N/A"),
                    Some(got) => (got.to_string(), want != "N/A" && printed_as(got, want)),
                },
            },
            "list" => {
                let at = f.find(&fact.at);
                let got: Vec<String> = (0..f.children(&at)).map(|i| f.number(&step(&at, i)).to_string()).collect();
                (got.join(","), got.join(",") == want)
            }
            "interval" => {
                let count = f.named(&format!("chans.[{}].count", fact.at));
                let at = f.find(&format!("chans.[{}].channels", fact.at));
                let mut got = vec![count.to_string()];
                got.extend((0..f.children(&at)).map(|i| f.number(&step(&at, i)).to_string()));
                (got.join(","), got.join(",") == want)
            }
            "cell" => {
                let run = f.find(places[0]);
                let numchan = f.named("numchan") as usize;
                let got = f.number(&step(&run, index(1) * numchan + index(2)));
                (got.to_string(), got as f32 == parse(want) as f32)
            }
            "sum" => {
                let run = f.find(&fact.at);
                let got: f64 = (0..f.children(&run)).map(|i| f64::from(f.number(&step(&run, i)) as f32)).sum();
                (got.to_string(), same(got, parse(want)))
            }
            "line" => {
                let (i, label) = fact.at.split_once(',').unwrap();
                let line = format!("lines.[{i}]");
                let (label_at, value_at) = (f.find(&format!("{line}.label")), f.find(&format!("{line}.value")));
                let got = (f.text(&label_at), f.text(&value_at).trim().to_string());
                let agrees = got == (label.to_string(), want.to_string());
                (format!("{got:?}"), agrees)
            }
            "notes" => {
                let at = f.find("notes");
                let got = f.ev.node(&f.doc, &at).unwrap().size_bits / 8;
                (got.to_string(), got.to_string() == want)
            }
            "sample" => {
                let run = f.find("samples");
                let got = f.number(&step(&run, index(0)));
                (got.to_string(), got as f32 == parse(want) as f32)
            }
            "complex" => {
                let names = if fact.at == "0" { ["dc", "nyquist"] } else { ["real", "imaginary"] };
                let got = names.map(|n| f.named(&format!("bins.[{}].{n}", fact.at)) as f32);
                let (a, b) = want.split_once(',').unwrap();
                (format!("{got:?}"), got == [parse(a) as f32, parse(b) as f32])
            }
            "dc" => {
                let got = f.named("bins.[0].dc") as f32;
                (got.to_string(), got == parse(want) as f32)
            }
            other => panic!("{file}: a {other} fact is not one this test knows"),
        };
        if !agrees {
            wrong.push(format!("{file} {} {}: {got}, reference {want}", fact.kind, fact.at));
        }
    }
    facts.len()
}

/// Reads every file of a reference, checks that its name and its bytes give
/// the template it should have, and then every fact about it.
fn check_all(dir: &Path, facts: &BTreeMap<String, Vec<Fact>>) {
    let (mut checked, mut wrong) = (0, Vec::new());
    for (file, facts) in facts {
        let bytes = std::fs::read(dir.join(file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        let want = match file.rsplit_once('.').unwrap().1 {
            "pfd" => "pfd",
            "mask" => "prestomask",
            "stats" => "prestostats",
            "inf" => "prestoinf",
            "dat" => "prestodat",
            "fft" => "prestofft",
            other => panic!("{file}: no template for .{other}"),
        };
        let head = &bytes[..bytes.len().min(formats::SNIFF_WINDOW)];
        assert_eq!(formats::sniff_named(head, bytes.len() as u64, file), Some(want), "{file}");
        // The three that are known without their names.
        if matches!(want, "pfd" | "prestoinf" | "prestostats") {
            assert_eq!(formats::sniff(head, bytes.len() as u64), Some(want), "{file}");
        }
        let len = bytes.len() as u64;
        let mut f = Open { doc: Document::new(MemSource(bytes)), ev: Evaluator::new(formats::builtin(want).unwrap()) };
        assert_eq!(f.ev.node(&f.doc, &[]).unwrap().size_bits, len * 8, "{file}: the template does not cover the file");
        checked += check(&mut f, facts, file, &mut wrong);
    }
    assert!(wrong.is_empty(), "{} of {checked} facts differ:\n  {}", wrong.len(), wrong.join("\n  "));
    eprintln!("{checked} facts in {} files agree", facts.len());
}

#[test]
fn the_collections_presto_files_read_as_an_independent_reader_reads_them() {
    let Some(dir) = qubero_samples::dir("presto") else {
        eprintln!("{}", qubero_samples::missing());
        return;
    };
    check_all(dir.parent().unwrap(), &reference(include_str!("fixtures/radio/presto.tsv")));
}

#[test]
fn larger_prepfold_files_read_as_an_independent_reader_reads_them() {
    let Some(dir) = std::env::var_os("QUBERO_PRESTO").map(PathBuf::from) else {
        eprintln!("skipped: QUBERO_PRESTO does not name a folder of PRESTO files");
        return;
    };
    let text = std::fs::read_to_string(dir.join("presto_reference.tsv")).expect("a presto_reference.tsv in QUBERO_PRESTO");
    check_all(&dir, &reference(&text));
}

/// `.dat` is a common extension and `.dat` and `.fft` files have no header, so
/// the test they are recognised by is run on the front of every file in the
/// collection as if the file had that name. The files that pass have to be
/// the ones that are 32-bit floats.
#[test]
fn no_other_file_in_the_collection_would_pass_as_a_dat_or_an_fft() {
    let mut read = 0;
    let mut passed = Vec::new();
    for root in qubero_samples::roots() {
        let mut folders = vec![root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).unwrap().flatten() {
                let (path, kind) = (entry.path(), entry.file_type().unwrap());
                if kind.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
                    folders.push(path);
                } else if kind.is_file() {
                    let mut head = Vec::new();
                    File::open(&path).unwrap().take(formats::SNIFF_WINDOW as u64).read_to_end(&mut head).unwrap();
                    let len = entry.metadata().unwrap().len();
                    read += 1;
                    for (name, template) in [("x.dat", "prestodat"), ("x.fft", "prestofft")] {
                        if formats::sniff_named(&head, len, name) == Some(template) {
                            passed.push(format!("{} as {name}", path.strip_prefix(&root).unwrap().display()));
                        }
                    }
                }
            }
        }
    }
    if read == 0 {
        eprintln!("{}", qubero_samples::missing());
        return;
    }
    passed.sort();
    let floats = ["presto/GBT_J1807-0847.dat", "presto/GBT_J1807-0847.fft", "presto/synth_cs.fft"];
    let want: Vec<String> = floats.iter().flat_map(|f| [format!("{f} as x.dat"), format!("{f} as x.fft")]).collect();
    assert_eq!(passed, want, "of {read} files");
    eprintln!("{read} files tried as a .dat and as an .fft");
}
