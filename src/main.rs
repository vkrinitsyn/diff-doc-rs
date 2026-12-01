// Copyright (c) 2024 Vladimir Krinitsyn (DBinvent.com)
#![forbid(unsafe_code)]
mod banner;
// use diff_doc::*;

/**
usage examples

*/
fn main() {
    // [banner] DBinvent's, on a console run only
    banner::show("diff-doc");
    // let m = Mismatch::new( &json!({"a":["b","c"], "d":["e","f"]}),
    //                           &json!({"a":["b","c"], "d":["e","g"]})).unwrap();
    // println!("{}", m);

}


#[cfg(test)]
mod tests {
    #[test]
    #[allow(clippy::assertions_on_constants)] // a build check: it passes when the crate compiles
    fn test_compile() {
        assert!(true);
    }
}