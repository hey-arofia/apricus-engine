mod common;

use common::run_tokenizer_fixture;

fn fixture_dir() -> String {
    std::env::var("APRICUS_HTML5LIB_TESTS").unwrap_or_else(|_| "tests/html5lib-tests".to_string())
}

#[test]
fn html5lib_tokenizer_fixtures() {
    let dir = format!("{}/tokenizer", fixture_dir());
    let mut entries: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("failed to read fixture directory {dir}: {error}"))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "test"))
        .collect();
    entries.sort();
    let mut total_passed = 0;
    let mut all_failures = Vec::new();
    for path in entries {
        let path_str = path.to_string_lossy().to_string();
        let xml_violation = path
            .file_name()
            .is_some_and(|name| name == "xmlViolation.test");
        let (passed, failures) = run_tokenizer_fixture(&path_str, xml_violation);
        let label = path
            .file_name()
            .map(|name| name.to_string_lossy().to_string())
            .unwrap_or_default();
        eprintln!(
            "tokenizer fixture {label}: {passed} passed, {} failed",
            failures.len()
        );
        total_passed += passed;
        all_failures.extend(failures);
    }
    eprintln!("tokenizer total passed: {total_passed}");
    if !all_failures.is_empty() {
        let preview: Vec<String> = all_failures.iter().take(40).cloned().collect();
        panic!(
            "{} tokenizer failures out of {} runs\n{}",
            all_failures.len(),
            total_passed + all_failures.len(),
            preview.join("\n")
        );
    }
}
