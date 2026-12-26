//! What the protocol macros reject, and what they say about it. After changing
//! a message on purpose, run with `TRYBUILD=overwrite` and review the diff.

#[test]
fn macros_reject_bad_input() {
    trybuild::TestCases::new().compile_fail("tests/ui/*.rs");
}
