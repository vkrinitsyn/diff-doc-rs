// Copyright (c) 2024 Vladimir Krinitsyn (DBinvent.com)
//! [cli] The `diff_doc` command line: the library's diff, apply and intersection check on files.
//!
//! ```text
//! diff_doc diff  <base> <input> [--format F] [--out FILE]
//!     the difference that makes <input> of <base>, as JSON (`Mismatches`, the library's own form)
//! diff_doc apply <doc> <diff> [--format F] [--out FILE] [--keep-going]
//!     <doc> with the difference applied, written in its format
//! diff_doc check <diff-a> <diff-b>
//!     whether two differences intersect: disjoint ones apply in either order to the same result
//! ```
//!
//! A document's format is its file's extension - json, yaml/yml, toml, xml, bson (feature
//! `bson`); txt, text, or any other is text, diffed by line - unless `--format` names it. `-`
//! reads standard input. Exit codes: 0 - done (diff: no difference; check: disjoint); 1 - diff:
//! a difference; apply: changes not applied (with --keep-going); check: they intersect; 2 - an
//! error, with its code (DD-E6nn).
use std::io::{Read, Write};

use crate::generic::{self, GenericValue};
use crate::{diff, txt, MismatchDoc, MismatchDocCow, MismatchDocMut, Mismatches};

/// a document's format, as the command line takes it
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocFormat {
    Json,
    Yaml,
    Toml,
    Xml,
    Bson,
    Text,
}

impl DocFormat {
    /// by its name: --format's, or a file's extension; None for one not known
    pub fn named(name: &str) -> Option<DocFormat> {
        Some(match name.to_ascii_lowercase().as_str() {
            "json" => DocFormat::Json,
            "yaml" | "yml" => DocFormat::Yaml,
            "toml" => DocFormat::Toml,
            "xml" => DocFormat::Xml,
            "bson" => DocFormat::Bson,
            "text" | "txt" => DocFormat::Text,
            _ => return None,
        })
    }

    /// a file's, by its extension: text when it has none or another
    pub fn of_file(file: &str) -> DocFormat {
        std::path::Path::new(file).extension().and_then(|e| e.to_str()).and_then(DocFormat::named).unwrap_or(DocFormat::Text)
    }
}

/// what a run ends with: its exit code and what it says on standard error
pub struct Outcome {
    pub code: i32,
    pub said: Vec<String>,
}

impl Outcome {
    fn ok(code: i32) -> Outcome {
        Outcome { code, said: Vec::new() }
    }
    fn error(msg: String) -> Outcome {
        Outcome { code: 2, said: vec![msg] }
    }
}

/// the parsed command line
#[derive(Debug, Default, PartialEq)]
struct Args {
    cmd: String,
    files: Vec<String>,
    format: Option<String>,
    out: Option<String>,
    keep_going: bool,
}

fn parse(args: &[String]) -> Result<Args, String> {
    let mut a = Args::default();
    let mut i = 0;
    // after `--` every argument is a file: one may start with `-`
    let mut files_only = false;
    while i < args.len() {
        let x = args[i].as_str();
        if files_only {
            if a.cmd.is_empty() { a.cmd = x.to_string() } else { a.files.push(x.to_string()) }
            i += 1;
            continue;
        }
        match x {
            "--" => files_only = true,
            "--format" | "-f" | "--out" | "-o" => {
                let v = args.get(i + 1).ok_or_else(|| tr!("cli.value", arg = x))?.clone();
                if x == "--format" || x == "-f" { a.format = Some(v) } else { a.out = Some(v) }
                i += 1;
            }
            "--keep-going" | "-k" => a.keep_going = true,
            _ if x.starts_with("--format=") => a.format = Some(x["--format=".len()..].to_string()),
            _ if x.starts_with("--out=") => a.out = Some(x["--out=".len()..].to_string()),
            _ if x.starts_with('-') && x != "-" => return Err(tr!("cli.unknown", arg = x)),
            _ if a.cmd.is_empty() => a.cmd = x.to_string(),
            _ => a.files.push(x.to_string()),
        }
        i += 1;
    }
    Ok(a)
}

/// The command line, without the program's name: what it did, said back - the output itself
/// written to `--out` or `stdout`
pub fn run(args: &[String], stdout: &mut dyn Write) -> Outcome {
    // help and version in the command's place only: elsewhere `help` is a file, `-h` a value
    match args.first().map(String::as_str) {
        None | Some("-h" | "--help" | "help") => {
            let _ = writeln!(stdout, "{}", tr!("cli.usage", version = env!("CARGO_PKG_VERSION")));
            return Outcome::ok(if args.is_empty() { 2 } else { 0 });
        }
        Some("-V" | "--version") => {
            let _ = writeln!(stdout, "diff_doc {}", env!("CARGO_PKG_VERSION"));
            return Outcome::ok(0);
        }
        _ => {}
    }
    let a = match parse(args) {
        Ok(a) => a,
        Err(e) => return Outcome::error(e),
    };
    let r = match a.cmd.as_str() {
        "diff" => two(&a, "<base> <input>").and_then(|_| diff_cmd(&a, stdout)),
        "apply" => two(&a, "<doc> <diff>").and_then(|_| apply_cmd(&a, stdout)),
        "check" => two(&a, "<diff-a> <diff-b>").and_then(|_| check_cmd(&a)),
        other => Err(tr!("cli.command", cmd = other)),
    };
    r.unwrap_or_else(Outcome::error)
}

/// exactly two files named, at most one of them standard input
fn two(a: &Args, what: &str) -> Result<(), String> {
    if a.files.len() != 2 {
        return Err(tr!("cli.files", cmd = a.cmd, what = what));
    }
    if a.files.iter().all(|f| f == "-") {
        return Err(tr!("cli.stdin"));
    }
    Ok(())
}

fn read(file: &str) -> Result<Vec<u8>, String> {
    let mut b = Vec::new();
    let r = if file == "-" { std::io::stdin().read_to_end(&mut b).map(|_| ()) } else { std::fs::read(file).map(|x| b = x) };
    r.map_err(|e| tr!("cli.read", file = file, err = e))?;
    Ok(b)
}

fn text(file: &str, bytes: Vec<u8>) -> Result<String, String> {
    String::from_utf8(bytes).map_err(|e| tr!("cli.parse", file = file, format = "UTF-8", err = e))
}

fn format_of(a: &Args, file: &str) -> Result<DocFormat, String> {
    match &a.format {
        Some(f) => DocFormat::named(f).ok_or_else(|| tr!("cli.format", format = f)),
        None => Ok(DocFormat::of_file(file)),
    }
}

/// a document file read as a GenericValue
fn doc(file: &str, f: DocFormat) -> Result<GenericValue, String> {
    let b = read(file)?;
    let bad = |name: &str, e: String| tr!("cli.parse", file = file, format = name, err = e);
    match f {
        DocFormat::Json => generic::from_json(&text(file, b)?).map_err(|e| bad("JSON", e.to_string())),
        DocFormat::Yaml => generic::from_yaml(&text(file, b)?).map_err(|e| bad("YAML", e.to_string())),
        DocFormat::Toml => generic::from_toml(&text(file, b)?).map_err(|e| bad("TOML", e.to_string())),
        DocFormat::Xml => generic::from_xml(&text(file, b)?).map_err(|e| bad("XML", e.to_string())),
        #[cfg(feature = "bson")]
        DocFormat::Bson => generic::from_bson(&b).map_err(|e| bad("BSON", e.to_string())),
        #[cfg(not(feature = "bson"))]
        DocFormat::Bson => Err(tr!("cli.no_bson")),
        DocFormat::Text => Err(bad("a document", String::new())),
    }
}

/// a GenericValue written in a format
fn write_doc(v: &GenericValue, f: DocFormat) -> Result<Vec<u8>, String> {
    let bad = |name: &str, e: String| tr!("cli.write_doc", format = name, err = e);
    Ok(match f {
        DocFormat::Json => {
            let mut s = generic::to_json(v).map_err(|e| bad("JSON", e.to_string()))?;
            s.push('\n');
            s.into_bytes()
        }
        DocFormat::Yaml => generic::to_yaml(v).map_err(|e| bad("YAML", e.to_string()))?.into_bytes(),
        DocFormat::Toml => generic::to_toml(v).map_err(|e| bad("TOML", e.to_string()))?.into_bytes(),
        DocFormat::Xml => generic::to_xml(v).map_err(|e| bad("XML", e.to_string()))?.into_bytes(),
        #[cfg(feature = "bson")]
        DocFormat::Bson => generic::to_bson(v).map_err(|e| bad("BSON", e.to_string()))?,
        #[cfg(not(feature = "bson"))]
        DocFormat::Bson => return Err(tr!("cli.no_bson")),
        DocFormat::Text => return Err(bad("text", String::new())),
    })
}

/// the output to --out, else to `stdout`
fn emit(a: &Args, bytes: &[u8], stdout: &mut dyn Write) -> Result<(), String> {
    match &a.out {
        Some(f) if f != "-" => std::fs::write(f, bytes).map_err(|e| tr!("cli.write", file = f, err = e)),
        _ => stdout.write_all(bytes).and_then(|_| stdout.flush()).map_err(|e| tr!("cli.write", file = "-", err = e)),
    }
}

fn diff_cmd(a: &Args, stdout: &mut dyn Write) -> Result<Outcome, String> {
    let (base, input) = (&a.files[0], &a.files[1]);
    // the base's extension, or the input's when the base is standard input
    let f = format_of(a, if base == "-" { input } else { base })?;
    let (m, n) = if f == DocFormat::Text {
        let m = txt::Mismatch::new(&text(base, read(base)?)?, &text(input, read(input)?)?).map_err(|e| e.to_string())?;
        let n = m.len();
        (Mismatches::Text(m), n)
    } else {
        let m = diff::Mismatch::new(&doc(base, f)?, &doc(input, f)?).map_err(|e| e.to_string())?;
        let n = m.len();
        (Mismatches::Doc(m), n)
    };
    let mut out = serde_json::to_string_pretty(&m).map_err(|e| tr!("cli.write_doc", format = "JSON", err = e))?;
    out.push('\n');
    emit(a, out.as_bytes(), stdout)?;
    Ok(Outcome::ok(if n == 0 { 0 } else { 1 }))
}

/// a diff file: the JSON `diff` writes
fn mismatches(file: &str) -> Result<Mismatches, String> {
    serde_json::from_slice(&read(file)?).map_err(|e| tr!("cli.diff_file", file = file, err = e))
}

fn kind(m: &Mismatches) -> &'static str {
    match m {
        #[cfg(feature = "patch")]
        Mismatches::Patch(_) => "a patch",
        Mismatches::Doc(_) => "a document",
        Mismatches::Text(_) => "text",
    }
}

fn apply_cmd(a: &Args, stdout: &mut dyn Write) -> Result<Outcome, String> {
    let (file, dfile) = (&a.files[0], &a.files[1]);
    let f = format_of(a, file)?;
    let m = mismatches(dfile)?;
    let mut said = Vec::new();
    let out = match (&m, f) {
        (Mismatches::Text(t), DocFormat::Text) => t.apply(&text(file, read(file)?)?).map_err(|e| e.to_string())?.into_bytes(),
        (Mismatches::Doc(d), f) if f != DocFormat::Text => {
            let mut v = doc(file, f)?;
            // --keep-going: every change tried, the ones that did not apply said; else the
            // first that does not apply stops it, nothing written
            said = d.apply_mut(&mut v, !a.keep_going).map_err(|e| e.to_string())?.iter().map(|e| e.to_string()).collect();
            write_doc(&v, f)?
        }
        _ => return Err(tr!("cli.kind", diff = kind(&m), file = file)),
    };
    emit(a, &out, stdout)?;
    if said.is_empty() {
        Ok(Outcome::ok(0))
    } else {
        let mut all = vec![tr!("cli.not_applied", n = said.len())];
        all.extend(said);
        Ok(Outcome { code: 1, said: all })
    }
}

fn check_cmd(a: &Args) -> Result<Outcome, String> {
    let (x, y) = (mismatches(&a.files[0])?, mismatches(&a.files[1])?);
    let found = match (&x, &y) {
        (Mismatches::Doc(p), Mismatches::Doc(q)) => p.intersections(q),
        (Mismatches::Text(p), Mismatches::Text(q)) => p.intersections(q),
        #[cfg(feature = "patch")]
        (Mismatches::Patch(p), Mismatches::Patch(q)) => p.intersections(q),
        _ => return Err(tr!("cli.kinds", a = kind(&x), b = kind(&y))),
    }
    .map_err(|e| e.to_string())?;
    if found.is_empty() {
        return Ok(Outcome { code: 0, said: vec![tr!("cli.disjoint")] });
    }
    let mut said = vec![tr!("cli.intersect", n = found.len())];
    said.extend(found.iter().map(|i| i.to_string()));
    Ok(Outcome { code: 1, said })
}

#[cfg(test)]
#[path = "cli_test.rs"]
mod cli_test;
