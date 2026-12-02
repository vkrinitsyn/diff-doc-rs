// Copyright (c) 2024 Vladimir Krinitsyn (DBinvent.com)
//! [cli] The command line on files of a directory of its own: diff, apply, check, every format,
//! and each refusal by its code (the same in every language).
use super::*;
use crate::generic;

/// a directory of its own for one test, removed when dropped
struct Dir(std::path::PathBuf);

impl Dir {
    fn new(tag: &str) -> Dir {
        let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let d = std::env::temp_dir().join(format!("diff-doc-cli-{}-{}-{}", tag, std::process::id(), n));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }
    fn file(&self, name: &str, body: &str) -> String {
        let p = self.0.join(name);
        std::fs::write(&p, body).unwrap();
        p.to_string_lossy().to_string()
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().to_string()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// a run: its outcome and what it wrote to standard output
fn cli(args: &[&str]) -> (Outcome, String) {
    let mut out = Vec::new();
    let o = run(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>(), &mut out);
    (o, String::from_utf8_lossy(&out).to_string())
}

fn code_of(o: &Outcome) -> String {
    o.said.first().map(|s| s.chars().take(7).collect()).unwrap_or_default()
}

#[test]
fn help_version_and_no_arguments() {
    let (o, out) = cli(&["--help"]);
    assert_eq!(o.code, 0);
    assert!(out.contains("diff_doc diff") && out.contains("diff_doc apply") && out.contains("diff_doc check"), "{}", out);
    let (o, out) = cli(&[]);
    assert_eq!(o.code, 2, "no command: the usage, and an error's code");
    assert!(out.contains("diff_doc diff"));
    let (o, out) = cli(&["-V"]);
    assert_eq!((o.code, out.trim().to_string()), (0, format!("diff_doc {}", env!("CARGO_PKG_VERSION"))));
}

#[test]
fn a_document_diffed_then_applied_is_the_input_in_every_text_format() {
    let d = Dir::new("formats");
    let cases = [
        ("json", r#"{"a": 1, "b": [1, 2, 3], "c": {"d": "x"}}"#, r#"{"a": 2, "b": [1, 3, 4], "c": {"d": "x", "e": true}}"#),
        ("yaml", "a: 1\nb: [1, 2, 3]\nc:\n  d: x\n", "a: 2\nb: [1, 3, 4]\nc:\n  d: x\n  e: true\n"),
        ("toml", "a = 1\nb = [1, 2, 3]\n[c]\nd = \"x\"\n", "a = 2\nb = [1, 3, 4]\n[c]\nd = \"x\"\ne = true\n"),
        ("xml", "<root><a>1</a><c><d>x</d></c></root>", "<root><a>2</a><c><d>x</d><e>y</e></c></root>"),
    ];
    for (ext, base, input) in cases {
        let b = d.file(&format!("base.{ext}"), base);
        let i = d.file(&format!("input.{ext}"), input);
        let p = d.path(&format!("{ext}.diff.json"));
        let (o, _) = cli(&["diff", &b, &i, "--out", &p]);
        assert_eq!(o.code, 1, "{ext}: a difference: {:?}", o.said);
        assert!(std::fs::read_to_string(&p).unwrap().contains("\"Doc\""), "{ext}: a document's diff");
        let r = d.path(&format!("result.{ext}"));
        let (o, _) = cli(&["apply", &b, &p, "-o", &r]);
        assert_eq!(o.code, 0, "{ext}: applied: {:?}", o.said);
        let got = doc(&r, DocFormat::of_file(&r)).unwrap();
        assert_eq!(got, doc(&i, DocFormat::of_file(&i)).unwrap(), "{ext}: base + diff = input");
        // no difference: exit 0, an empty diff
        let (o, out) = cli(&["diff", &b, &b]);
        assert_eq!(o.code, 0, "{ext}: the same document");
        assert!(out.contains("\"Doc\": []"), "{ext}: {}", out);
    }
}

#[test]
fn text_is_diffed_by_line_and_applied() {
    let d = Dir::new("text");
    let b = d.file("base.txt", "one\ntwo\nthree\n");
    let i = d.file("input.txt", "one\n2\nthree\nfour\n");
    let (o, diff) = cli(&["diff", &b, &i]);
    assert_eq!(o.code, 1);
    assert!(diff.contains("\"Text\""), "{}", diff);
    let p = d.file("t.diff.json", &diff);
    let (o, out) = cli(&["apply", &b, &p]);
    assert_eq!((o.code, out.as_str()), (0, "one\n2\nthree\nfour\n"));
    // --format text over an extension
    let (o, _) = cli(&["diff", &d.file("a.json", "x\n"), &d.file("b.json", "y\n"), "--format", "text"]);
    assert_eq!(o.code, 1, "{:?}", o.said);
}

#[test]
fn check_says_whether_two_diffs_intersect() {
    let d = Dir::new("check");
    let base = d.file("base.json", r#"{"a": 1, "b": 1, "c": 1}"#);
    let diff_of = |name: &str, body: &str| {
        let (_, out) = cli(&["diff", &base, &d.file(&format!("{name}.json"), body)]);
        d.file(&format!("{name}.diff.json"), &out)
    };
    let a = diff_of("a", r#"{"a": 2, "b": 1, "c": 1}"#);
    let b = diff_of("b", r#"{"a": 1, "b": 2, "c": 1}"#);
    let c = diff_of("c", r#"{"a": 3, "b": 1, "c": 1}"#);
    let (o, _) = cli(&["check", &a, &b]);
    assert_eq!(o.code, 0, "disjoint: {:?}", o.said);
    let (o, _) = cli(&["check", &a, &c]);
    assert_eq!(o.code, 1, "both change a: {:?}", o.said);
    assert!(o.said.len() >= 2, "the intersection said: {:?}", o.said);
    // disjoint ones apply in either order to the same result
    let ab = d.path("ab.json");
    let ba = d.path("ba.json");
    cli(&["apply", &base, &a, "-o", &d.path("a1.json")]);
    cli(&["apply", &d.path("a1.json"), &b, "-o", &ab]);
    cli(&["apply", &base, &b, "-o", &d.path("b1.json")]);
    cli(&["apply", &d.path("b1.json"), &a, "-o", &ba]);
    assert_eq!(doc(&ab, DocFormat::Json).unwrap(), doc(&ba, DocFormat::Json).unwrap());
    assert_eq!(doc(&ab, DocFormat::Json).unwrap(), generic::from_json(r#"{"a": 2, "b": 2, "c": 1}"#).unwrap());
}

#[test]
fn keep_going_applies_what_it_can_and_says_the_rest() {
    let d = Dir::new("keep");
    let base = d.file("base.json", r#"{"a": {"x": 1}, "b": 1}"#);
    let (_, out) = cli(&["diff", &base, &d.file("input.json", r#"{"a": {"x": 2}, "b": 2}"#)]);
    let p = d.file("p.diff.json", &out);
    // a document without `a`: that change cannot apply
    let other = d.file("other.json", r#"{"b": 1}"#);
    let (o, _) = cli(&["apply", &other, &p]);
    assert_eq!(o.code, 2, "stopped at the first: {:?}", o.said);
    let r = d.path("kept.json");
    let (o, _) = cli(&["apply", &other, &p, "--keep-going", "-o", &r]);
    assert_eq!(o.code, 1, "{:?}", o.said);
    assert_eq!(code_of(&o), "DD-E613");
    assert_eq!(doc(&r, DocFormat::Json).unwrap(), generic::from_json(r#"{"b": 2}"#).unwrap(), "the rest written");
}

#[test]
fn refusals_by_their_codes() {
    let d = Dir::new("refuse");
    let j = d.file("a.json", "{}");
    // [review 2026-12-02] a command that is none: E614, an option that is none: E601
    assert_eq!(code_of(&cli(&["nonsense", &j, &j]).0), "DD-E614");
    assert_eq!(code_of(&cli(&["diff", &j, &j, "--bogus"]).0), "DD-E601");
    assert_eq!(code_of(&cli(&["diff", &j, &j, "--format"]).0), "DD-E602");
    assert_eq!(code_of(&cli(&["diff", &j]).0), "DD-E603");
    assert_eq!(code_of(&cli(&["diff", &j, &d.path("none.json")]).0), "DD-E604");
    assert_eq!(code_of(&cli(&["diff", &j, &d.file("bad.json", "{not json")]).0), "DD-E605");
    assert_eq!(code_of(&cli(&["diff", &j, &j, "--format", "csv"]).0), "DD-E606");
    assert_eq!(code_of(&cli(&["apply", &j, &d.file("x.diff.json", "[1, 2]")]).0), "DD-E610");
    // a text diff on a document
    let (_, t) = cli(&["diff", &d.file("a.txt", "a\n"), &d.file("b.txt", "b\n")]);
    let t = d.file("t.diff.json", &t);
    assert_eq!(code_of(&cli(&["apply", &j, &t]).0), "DD-E611");
    let (_, doc_diff) = cli(&["diff", &j, &d.file("b.json", r#"{"a": 1}"#)]);
    let dd = d.file("d.diff.json", &doc_diff);
    assert_eq!(code_of(&cli(&["check", &t, &dd]).0), "DD-E612");
    assert_eq!(code_of(&cli(&["diff", &j, &j, "-o", &d.path("no/such/dir/out.json")]).0), "DD-E609");
    for o in [cli(&["diff", &j, &j]).0, cli(&["check", &dd, &dd]).0] {
        assert!(o.code <= 1, "{:?}", o.said);
    }
}

#[cfg(feature = "bson")]
#[test]
fn bson_documents_round_trip() {
    let d = Dir::new("bson");
    let b = d.path("base.bson");
    let i = d.path("input.bson");
    std::fs::write(&b, generic::to_bson(&generic::from_json(r#"{"a": 1, "s": "x"}"#).unwrap()).unwrap()).unwrap();
    std::fs::write(&i, generic::to_bson(&generic::from_json(r#"{"a": 2, "s": "x", "t": [1, 2]}"#).unwrap()).unwrap()).unwrap();
    let p = d.path("b.diff.json");
    assert_eq!(cli(&["diff", &b, &i, "-o", &p]).0.code, 1);
    let r = d.path("r.bson");
    assert_eq!(cli(&["apply", &b, &p, "-o", &r]).0.code, 0);
    assert_eq!(doc(&r, DocFormat::Bson).unwrap(), doc(&i, DocFormat::Bson).unwrap());
}

#[test]
fn formats_by_name_and_extension() {
    assert_eq!(DocFormat::named("YML"), Some(DocFormat::Yaml));
    assert_eq!(DocFormat::named("csv"), None);
    assert_eq!(DocFormat::of_file("a/b.toml"), DocFormat::Toml);
    assert_eq!(DocFormat::of_file("README"), DocFormat::Text);
    assert_eq!(DocFormat::of_file("notes.md"), DocFormat::Text);
}

/// [review 2026-12-02] help and version in the command's place only: `help` elsewhere is a file
#[test]
fn help_is_a_file_after_the_command() {
    let d = Dir::new("helpfile");
    let base = d.file("base.json", r#"{"a": 1}"#);
    let help = d.file("help", r#"{"a": 2}"#);
    let (o, out) = cli(&["diff", &base, &help, "--format", "json"]);
    assert_eq!(o.code, 1, "a file named help is diffed: {:?}", o.said);
    assert!(out.contains("\"Doc\""), "{}", out);
    // and -h as the value of -o is a file name, not the help
    let r = d.path("-h");
    let (o, _) = cli(&["diff", &base, &help, "-f", "json", "-o", &r]);
    assert_eq!(o.code, 1);
    assert!(std::path::Path::new(&r).exists(), "written to the file named -h");
    let (o, out) = cli(&["help"]);
    assert_eq!(o.code, 0);
    assert!(out.contains("diff_doc check"));
}

/// [review 2026-12-02] a command that is none, no command, `--`, two standard inputs
#[test]
fn commands_files_after_double_dash_and_one_standard_input() {
    let d = Dir::new("cmd");
    let j = d.file("a.json", "{}");
    assert_eq!(code_of(&cli(&["nonsense", &j, &j]).0), "DD-E614");
    let (o, _) = cli(&["--out", &d.path("x.json")]);
    assert_eq!(code_of(&o), "DD-E614", "no command: {:?}", o.said);
    assert_eq!(code_of(&cli(&["diff", "-", "-", "--format", "json"]).0), "DD-E615");
    // after `--` a file may start with `-`
    let dash = d.file("-base.json", r#"{"a": 1}"#);
    let other = d.file("other.json", r#"{"a": 1}"#);
    let (o, _) = cli(&["diff", "--", &dash, &other]);
    assert_eq!(o.code, 0, "{:?}", o.said);
    // a relative name starting with `-`, taken as a file after `--`, an option before it
    let args = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let a = parse(&args(&["diff", "--", "-base.json", "-o"])).unwrap();
    assert_eq!((a.cmd.as_str(), a.files.clone(), a.out.clone()), ("diff", vec!["-base.json".to_string(), "-o".to_string()], None));
    assert!(parse(&args(&["diff", "-base.json", "x"])).is_err(), "before --, -base.json is an option");
}

/// [review 2026-12-02] the base from standard input: diff takes the input's extension
#[test]
fn a_base_from_standard_input_takes_the_inputs_format() {
    let a = Args { cmd: "diff".into(), files: vec!["-".into(), "in.yaml".into()], ..Default::default() };
    assert_eq!(format_of(&a, if a.files[0] == "-" { &a.files[1] } else { &a.files[0] }).unwrap(), DocFormat::Yaml);
}
