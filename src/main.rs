// Copyright (c) 2024 Vladimir Krinitsyn (DBinvent.com)
#![forbid(unsafe_code)]
mod banner;

/// [cli] `diff_doc diff | apply | check`: diff_doc::cli, its usage there and in README "Command line"
fn main() {
    // [banner] DBinvent's, on a console run only
    banner::show("diff-doc");
    let args: Vec<String> = std::env::args().skip(1).collect();
    let o = diff_doc::cli::run(&args, &mut std::io::stdout().lock());
    for s in &o.said {
        eprintln!("{}", s);
    }
    std::process::exit(o.code);
}


#[cfg(test)]
mod tests {
    #[test]
    #[allow(clippy::assertions_on_constants)] // a build check: it passes when the crate compiles
    fn test_compile() {
        assert!(true);
    }
}