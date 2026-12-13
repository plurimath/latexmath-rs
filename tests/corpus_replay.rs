//! Replays a pinned plurimath-testsuite latex generation extracted by
//! `.github/scripts/extract-corpus.py`. Set `LATEXMATH_CORPUS_CASES` to the
//! extracted JSON; `LATEXMATH_CORPUS_REPORT` optionally receives every outcome.
//!
//! Raw-tree rows compare the legacy raw parser's preprocessing, canonical tree
//! and refusal offsets (caller byte basis). Typed-model rows (feature `models`)
//! decode the expected Ruby model through the generated codec and compare it
//! with `Parser::parse_model` as typed values. A typed refusal must be refused
//! by `parse_model`; its byte offset is the caller offset the producer's
//! `Latexmath.parse` reports, taken from `parse_legacy_with_decimal` because
//! `parse_model` itself reports the preprocessed position. The derived
//! `MathSymbol` attributes `value` and `kind` are left out of the comparison
//! when the row's object does not record them (the rows were written before
//! the model declared them), as the producer's replay does.
#![cfg(feature = "models")]
use latexmath::Parser;
use serde::Deserialize;
use serde_json::{json, Value};

fn raw_failure(parser: &Parser, row: &Value) -> Option<String> {
    let input = row["input"]["str"].as_str().unwrap();
    let decimal = row["options"]["decimal"].as_str().unwrap_or(".");
    let result = parser.parse_legacy_with_decimal(input, decimal);
    if let Some(refusal) = row["expected"].get("refusal") {
        return match result {
            Ok(parsed) => Some(format!("accepted: {}", parsed.canonical())),
            Err(error) => {
                let expected = refusal["byte_offset"].as_u64().map(|v| v as usize);
                (error.byte_offset() != expected).then(|| {
                    format!(
                        "refusal offset {:?} != {:?}: {error}",
                        error.byte_offset(),
                        expected
                    )
                })
            }
        };
    }
    match result {
        Err(error) => Some(format!("refused: {error}")),
        Ok(parsed) => {
            let preprocessed = row["expected"]["preprocessed"]["str"].as_str();
            if preprocessed.is_some_and(|text| text != parsed.parsed_input) {
                Some(format!("preprocessed {:?}", parsed.parsed_input))
            } else if parsed.canonical() != row["expected"]["tree"] {
                Some(format!("tree {}", parsed.canonical()))
            } else {
                None
            }
        }
    }
}

/// Ruby `{node, fields}` / `{str}` / `{array}` model wire to the declared
/// portable JSON shape read by the generated codecs.
fn portable(node: &Value) -> Value {
    if let Some(text) = node.get("str") {
        return text.clone();
    }
    if let Some(items) = node.get("array") {
        return Value::Array(items.as_array().unwrap().iter().map(portable).collect());
    }
    let class = node["node"].as_str().unwrap();
    assert!(
        class.starts_with("Latexmath::Model::"),
        "unexpected model class {class}"
    );
    let mut object = serde_json::Map::new();
    for pair in node["fields"].as_array().unwrap() {
        object.insert(pair[0].as_str().unwrap().into(), portable(&pair[1]));
    }
    Value::Object(object)
}

/// `actual` without the derived `MathSymbol` attributes `value` and `kind`
/// that the matching object of `expected` does not record.
fn project(actual: &Value, expected: &Value) -> Value {
    match (actual, expected) {
        (Value::Object(a), Value::Object(e)) => {
            let symbol = a.contains_key("spelling");
            Value::Object(
                a.iter()
                    .filter(|(key, _)| {
                        !(symbol
                            && matches!(key.as_str(), "value" | "kind")
                            && !e.contains_key(*key))
                    })
                    .map(|(key, value)| {
                        (
                            key.clone(),
                            project(value, e.get(key).unwrap_or(&Value::Null)),
                        )
                    })
                    .collect(),
            )
        }
        (Value::Array(a), Value::Array(e)) => Value::Array(
            a.iter()
                .enumerate()
                .map(|(i, item)| project(item, e.get(i).unwrap_or(&Value::Null)))
                .collect(),
        ),
        _ => actual.clone(),
    }
}

fn typed_failure(parser: &Parser, row: &Value) -> Option<String> {
    use latexmath::generated::json_codecs::read_Latexmath_Model_Document_json;
    let input = row["input"]["str"].as_str().unwrap();
    let decimal = row["options"]["decimal"].as_str().unwrap_or(".");
    let result = parser.parse_model(input, decimal);
    if let Some(refusal) = row["expected"].get("refusal") {
        if let Ok(model) = result {
            return Some(format!("accepted: {model:?}"));
        }
        let expected = refusal["byte_offset"].as_u64().map(|v| v as usize);
        return match parser.parse_legacy_with_decimal(input, decimal) {
            Err(error) if error.byte_offset() == expected => None,
            Err(error) => Some(format!(
                "refusal caller offset {:?} != {expected:?}: {error}",
                error.byte_offset()
            )),
            Ok(_) => Some("refused by parse_model, accepted by the legacy parse".to_string()),
        };
    }
    let expected =
        match read_Latexmath_Model_Document_json(&portable(&row["expected"]["tree"]).to_string()) {
            Ok(model) => model,
            Err(error) => return Some(format!("expected model does not decode: {error:?}")),
        };
    match result {
        Err(error) => Some(format!("refused: {error}")),
        Ok(model) => {
            let expected = serde_json::to_value(&expected).unwrap();
            let actual = project(&serde_json::to_value(&model).unwrap(), &expected);
            (actual != expected).then(|| format!("model {actual}"))
        }
    }
}

mod common;

fn replay() {
    let path = std::env::var("LATEXMATH_CORPUS_CASES").expect("LATEXMATH_CORPUS_CASES");
    let text = std::fs::read_to_string(path).unwrap();
    // Raw trees nest deeper than serde_json's default limit of 128.
    let mut reader = serde_json::Deserializer::from_str(&text);
    reader.disable_recursion_limit();
    let corpus = Value::deserialize(&mut reader).unwrap();
    let parser = Parser::new().unwrap();
    let mut outcomes = Vec::new();
    let mut failures = 0usize;
    for row in common::active_rows(corpus["cases"].as_array().unwrap()) {
        let started = std::time::Instant::now();
        let failure = match row["boundary"].as_str().unwrap() {
            "raw-tree" => raw_failure(&parser, row),
            "typed-model" => typed_failure(&parser, row),
            other => panic!("{}: undeclared boundary {other}", row["id"]),
        };
        let millis = started.elapsed().as_millis() as u64;
        if millis >= 2000 {
            eprintln!("slow row {} [{}]: {millis} ms", row["id"], row["boundary"]);
        }
        failures += usize::from(failure.is_some());
        let failure = failure.map(|f| f.chars().take(800).collect::<String>());
        outcomes.push(json!({"id": row["id"], "boundary": row["boundary"], "failure": failure, "millis": millis}));
    }
    let report = json!({
        "generation": corpus["generation"],
        "revision": corpus["revision"],
        "executed": outcomes.len(),
        "failed": failures,
        "outcomes": outcomes,
    });
    if let Ok(out) = std::env::var("LATEXMATH_CORPUS_REPORT") {
        std::fs::write(out, serde_json::to_string_pretty(&report).unwrap()).unwrap();
    }
    let shown: Vec<_> = outcomes
        .iter()
        .filter(|o| !o["failure"].is_null())
        .take(20)
        .collect();
    assert_eq!(
        failures,
        0,
        "{failures} of {} rows failed: {shown:#?}",
        outcomes.len()
    );
}

#[test]
#[ignore = "pinned generation replay runs in platform CI"]
fn pinned_generation_replay() {
    // The larger stack is for the test's own recursive JSON values.
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(replay)
        .unwrap()
        .join()
        .unwrap();
}
