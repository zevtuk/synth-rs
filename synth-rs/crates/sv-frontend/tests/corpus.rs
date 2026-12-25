use std::fs;
use sv_frontend::parse_file;

fn fixtures(dir: &str, check: impl Fn(&str, &str)) {
    let mut count = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension() != Some("sv".as_ref()) {
            continue;
        }
        let source = fs::read_to_string(&path).unwrap();
        check(path.to_str().unwrap(), &source);
        count += 1;
    }
    assert!(count > 0, "no fixtures in {dir}");
}

#[test]
fn positive_files_parse_completely() {
    fixtures("tests/positive", |path, src| {
        let file = parse_file(path, src).unwrap_or_else(|err| panic!("{err}"));
        assert!(!file.items.is_empty(), "{path}");
        assert_eq!(file.span.end, src.len() as u64, "{path}");
    });
}

#[test]
fn negative_files_report_exact_diagnostics() {
    fixtures("tests/negative", |path, src| {
        let expected = src.lines().next().unwrap().strip_prefix("// ").unwrap();
        let err = parse_file(path, src).expect_err(path);
        assert!(
            err.to_string().starts_with(&format!("{path}:{expected}: ")),
            "{err}, expected {expected}"
        );
        assert!(
            err.span.start < err.span.end && err.span.end <= src.len() as u64,
            "{path}"
        );
    });
}
