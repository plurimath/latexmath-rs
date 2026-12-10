// Reproduces plurimath-rs#65: parses every KaTeX screenshotter source
// (tests/katex_sources.json, extracted from ss_data.yaml per
// logifos-corpus's reference.rs extraction) and reports the outcome of
// each, so the grammar gaps have one classified list to fix against.

use std::collections::BTreeMap;

#[test]
fn classifies_the_katex_screenshotter_sources() {
    let sources: BTreeMap<String, String> = serde_json::from_str(
        include_str!("katex_sources.json"),
    )
    .expect("katex_sources.json is valid JSON");
    let parser = latexmath::Parser::new().expect("parser builds");
    let mut converted = Vec::new();
    let mut parse_errors = Vec::new();
    let mut other = Vec::new();

    for (name, source) in &sources {
        match parser.parse(source) {
            Ok(_) => converted.push(name.clone()),
            Err(error) => {
                let text = error.to_string();
                if text.contains("INCOMPLETE_TEXT_TRANSLATION") {
                    other.push((name.clone(), text.lines().next().unwrap_or("").to_string()));
                } else {
                    parse_errors.push((name.clone(), text.lines().next().unwrap_or("").to_string()));
                }
            }
        }
    }

    let report = serde_json::json!({
        "converted": converted,
        "parse_errors": parse_errors,
        "other": other,
    });
    std::fs::write("/tmp/katex-classification.json", report.to_string()).unwrap();
    println!("converted: {}", converted.len());
    println!("PARSE_ERROR: {} -> {:#?}", parse_errors.len(), parse_errors);
    println!("other refusals: {} -> {:#?}", other.len(), other);
    // Report-only for now; the fix slices turn these into assertions.
}
