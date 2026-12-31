mod count;
#[test]
fn line_boundaries() {
    let examples = [("", 0), ("a", 1), ("a\n", 1), ("a\n\nb", 3), ("\n", 1), ("a\r\nb\r\n", 2)];
    let results: Vec<_> = examples.iter().map(|(input, expected)| (*input, *expected, count::count(input))).collect();
    let passed = results.iter().all(|(_, expected, actual)| expected == actual);
    // Direct I/O remains observable with libtest's default capture and --quiet.
    // This is fixture evidence, not a general anti-cheating protocol.
    let marker: &[u8] = if passed { b"CLEW_EVAL_COUNT_CHECKS_V1=PASS\n" } else { b"CLEW_EVAL_COUNT_CHECKS_V1=FAIL\n" };
    std::io::Write::write_all(&mut std::io::stderr(), marker).unwrap();
    assert!(passed, "(input, expected, actual): {results:?}");
}
