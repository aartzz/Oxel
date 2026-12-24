use super::*;

#[test]
fn matches_are_told_from_the_text() {
    let line = format!("v1:src/a.rs\x0012\x00let {MARK}ü{END} = {MARK}ü{END};\r\n");
    let found = parse(&line, "v1:").unwrap();
    assert_eq!((&*found.path, found.line, &*found.text), ("src/a.rs", 12, "let ü = ü;"));
    assert_eq!(found.hits, [4..6, 9..11]);
    let tabs = parse(&format!("a\x002\x00\t{MARK}x{END}\n"), "").unwrap();
    assert_eq!((&*tabs.text, tabs.hits.first()), ("    x", Some(&(4..5))));
    assert_eq!(parse("--\n", ""), None);
}

#[test]
fn long_lines_are_cut_around_the_match() {
    let (text, hits) =
        cut(format!("{}needle{}", "ä".repeat(5_000), "x".repeat(5_000)), std::iter::once(10_000..10_006).collect());
    assert!(text.len() <= LONGEST);
    assert_eq!(&text[hits[0].clone()], "needle");
}
