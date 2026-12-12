// Acceptance for plurimath-rs#65: the KaTeX screenshotter corpus through
// the shared PARG artifact. The Ruby SSOT (latexmath at the commit pinned
// in UPSTREAM.json) parses 123 of the 128 sources; this test asserts the
// same parity here — the engine must not fall behind the SSOT, and no
// source may crash the parser (a refusal is always a ParseError).
//
// The report (every outcome, with the offset context of each refusal) is
// written to /tmp/katex-classification.json for the failing-source
// triage; run with --nocapture to see the summary counts.

use std::collections::BTreeMap;

fn katex_sources() -> BTreeMap<String, String> {
    serde_json::from_str(include_str!("katex_sources.json"))
        .expect("katex_sources.json is valid JSON")
}

#[test]
fn keeps_ssot_parity_on_the_katex_screenshotter_corpus() {
    let sources = katex_sources();
    let parser = latexmath::Parser::new().expect("parser builds");
    let mut converted = Vec::new();
    let mut parse_errors = Vec::new();
    let mut other = Vec::new();

    for (name, source) in &sources {
        match parser.parse(source) {
            Ok(_) => converted.push(name.clone()),
            Err(error) => {
                let text = error.to_string();
                let offender: Option<String> = {
                    let re = regex::Regex::new(r"offset (\d+)").unwrap();
                    re.captures(&text).map(|c| {
                        let at: usize = c[1].parse().unwrap_or(0);
                        let start = at.saturating_sub(2);
                        source.chars().skip(start).take(16).collect::<String>()
                    })
                };
                let line = text.lines().next().unwrap_or("").to_string();
                if text.contains("INCOMPLETE_TEXT_TRANSLATION") {
                    other.push((name.clone(), line));
                } else {
                    parse_errors.push((
                        name.clone(),
                        format!("{} [at: {}]", line, offender.unwrap_or_default()),
                    ));
                }
            }
        }
    }

    let report = serde_json::json!({
        "converted": converted,
        "parse_errors": parse_errors,
        "other": other,
    });
    // std::env::temp_dir(): /tmp does not exist on every CI target.
    let report_path = std::env::temp_dir().join("katex-classification.json");
    std::fs::write(&report_path, report.to_string()).unwrap();
    println!("report: {}", report_path.display());

    println!("converted: {}", converted.len());
    println!("PARSE_ERROR: {}", parse_errors.len());
    println!("other refusals: {}", other.len());

    // The SSOT-parity numbers: latexmath (the stage commit pinned in
    // UPSTREAM.json) converts 123 of the 128 sources and refuses 5 with a
    // ParseError (a stray closing delimiter, the three bare ~ ties, and
    // \mathreflectbox — a typo in KaTeX's own data). A converted-count
    // change means the SSOT moved; update the pin and this assertion
    // together.
    assert_eq!(
        converted.len(),
        123,
        "converted count drifted from the SSOT"
    );
    assert_eq!(
        converted.len() + parse_errors.len() + other.len(),
        sources.len()
    );
    assert!(other.is_empty(), "non-ParseError outcomes: {other:?}");
}
