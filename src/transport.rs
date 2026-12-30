//! The binding transport shared by the magnus (Ruby) and PyO3 (Python)
//! bindings: one envelope builder per request, so every host sees the same
//! JSON for the same input. A reply is always a JSON object; `ok` is false
//! when the engine refused the input, and `error` then names the category,
//! the message and the offsets the producer reports. The C ABI (`ffi`)
//! keeps its own v1 reply unchanged.
use serde_json::{json, Value};

pub const ABI_VERSION: u32 = 1;

/// The legacy raw-tree boundary (the producer's diagnostic boundary):
/// `text` is the preprocessed grammar input, `tree` the canonical tagged raw
/// tree whose slice offsets address `text`, `bound` the declared Rust
/// binding output. Error offsets address the caller input;
/// `grammar_byte_offset` retains the preprocessed position.
pub fn legacy_json(input: &str, decimal: &str) -> String {
    let input = input.to_owned();
    let decimal = decimal.to_owned();
    let parser = match crate::Parser::new() {
        Ok(parser) => parser,
        Err(error) => return error_envelope(&error).to_string(),
    };
    // The parse, the envelope build and the parsed tree's recursive Drop
    // run on the engine's big-stack worker; only the reply String crosses
    // back to the host thread.
    crate::parse_on_big_stack(move || {
        match parser.parse_legacy_with_decimal_inline(&input, &decimal) {
            Ok(parsed) => json!({
                "abi_version": ABI_VERSION,
                "ok": true,
                "input": parsed.input,
                "text": parsed.parsed_input,
                "decimal": parsed.decimal,
                "tree": parsed.canonical(),
                "bound": parsed.bound,
            }),
            Err(error) => error_envelope(&error),
        }
        .to_string()
    })
    .unwrap_or_else(|_| internal_error().to_string())
}

/// The typed model as the declared portable JSON of the generated codec.
/// Error offsets address the preprocessed input (the model parse reports
/// the preprocessed position).
#[cfg(feature = "models")]
pub fn model_json(input: &str, decimal: &str) -> String {
    let parser = match crate::Parser::new() {
        Ok(parser) => parser,
        Err(error) => return error_envelope(&error).to_string(),
    };
    let input = input.to_owned();
    let decimal = decimal.to_owned();
    crate::parse_on_big_stack(move || model_reply(&parser, &input, &decimal).to_string())
        .unwrap_or_else(|_| internal_error().to_string())
}

#[cfg(feature = "models")]
fn model_reply(parser: &crate::Parser, input: &str, decimal: &str) -> Value {
    match parser.parse_model(input, decimal) {
        Ok(model) => match crate::typed::to_portable_json(&model) {
            Ok(model) => json!({
                "abi_version": ABI_VERSION,
                "ok": true,
                "model": serde_json::from_str::<Value>(&model).expect("generated JSON codec"),
            }),
            Err(e) => {
                json!({"abi_version":ABI_VERSION,"ok":false,"error":{"category":"model_error","message":e.to_string(),"byte_offset":null,"offset_source":"preprocessed_input"}})
            }
        },
        Err(e) => match e {
            crate::typed::ModelError::Parse(error) => error_envelope(&error),
            error @ crate::typed::ModelError::Codec(_) => {
                json!({"abi_version":ABI_VERSION,"ok":false,"error":{"category":"model_error","message":error.to_string(),"byte_offset":null,"offset_source":"preprocessed_input"}})
            }
        },
    }
}

pub fn engine_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

/// A refusal in the envelope every host decodes the same way.
pub fn error_envelope(error: &crate::Error) -> Value {
    let resource = match error {
        crate::Error::Runtime(parsanol::parg::PargError::RecursionLimitExceeded {
            depth,
            max_depth,
        }) => Some(("recursion_limit", *depth, *max_depth)),
        crate::Error::Runtime(parsanol::parg::PargError::CallDepthLimitExceeded {
            depth,
            max_depth,
        }) => Some(("call_depth_limit", *depth, *max_depth)),
        _ => None,
    };
    if let Some((category, depth, max_depth)) = resource {
        return json!({"abi_version":ABI_VERSION,"ok":false,"error":{"category":category,"depth":depth,"max_depth":max_depth,"message":error.to_string(),"byte_offset":null,"offset_source":"preprocessed_input"}});
    }
    let (category, offset) = match error {
        crate::Error::UnsupportedDecimal(_) => ("invalid_argument", None),
        _ => ("parse_error", error.byte_offset()),
    };
    json!({"abi_version":ABI_VERSION,"ok":false,"error":{"category":category,"message":error.to_string(),"byte_offset":offset,"grammar_byte_offset":error.grammar_byte_offset(),"offset_source":if error.byte_offset().is_some() && matches!(error, crate::Error::Legacy { .. }) { "caller_utf8_bytes" } else { "preprocessed_input" }}})
}

fn internal_error() -> Value {
    json!({"abi_version":ABI_VERSION,"ok":false,"error":{"category":"internal_error","message":"native operation panicked"}})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_reply_carries_the_raw_boundary() {
        let reply: Value = serde_json::from_str(&legacy_json("a~b", ".")).unwrap();
        assert_eq!(reply["abi_version"], ABI_VERSION);
        assert_eq!(reply["ok"], true);
        assert_eq!(reply["text"], "a~b");
        assert_eq!(reply["tree"]["hash"][1][0]["sym"], "expression");
    }

    #[test]
    fn legacy_refusal_reports_the_caller_byte_offset() {
        let reply: Value = serde_json::from_str(&legacy_json("a}b", ".")).unwrap();
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"]["category"], "parse_error");
        assert!(reply["error"]["byte_offset"].is_u64());
        assert_eq!(
            reply["error"]["offset_source"], "caller_utf8_bytes",
            "legacy refusals report caller coordinates"
        );
        assert!(reply["error"]["grammar_byte_offset"].is_u64());
    }

    #[test]
    fn an_unsupported_decimal_is_an_invalid_argument() {
        let reply: Value = serde_json::from_str(&legacy_json("a", ";")).unwrap();
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"]["category"], "invalid_argument");
    }

    #[cfg(feature = "models")]
    #[test]
    fn model_reply_carries_the_portable_model() {
        let reply: Value = serde_json::from_str(&model_json("\\frac{a}{b}", ".")).unwrap();
        assert_eq!(reply["ok"], true);
        assert!(reply["model"].is_object());
    }

    #[cfg(feature = "models")]
    #[test]
    fn model_reply_carries_the_typed_symbols_node() {
        let reply: Value = serde_json::from_str(&model_json("\\Upsilon", ".")).unwrap();
        assert_eq!(reply["ok"], true);
        assert_eq!(
            reply["model"]["expression"]["symbols"]["spelling"],
            "Upsilon"
        );
        assert_eq!(reply["model"]["expression"]["symbols"]["kind"], "symbol");
    }

    // A long flat chain walks the grammar recursively, one level per
    // term: near the recursion limit the parse needs more machine stack
    // than the host thread carries (a stack overflow inside a magnus/PyO3
    // call aborts the host), and past it the engine refuses cleanly. The
    // 256 MiB worker keeps both cases inside the transport's reply; the
    // reply is asserted as text because its raw tree nests deeper than
    // any host thread can drop a materialized Value on.
    #[test]
    fn a_long_flat_sum_parses_near_the_limit_and_refuses_cleanly_past_it() {
        let near = std::iter::repeat_n("x", 200)
            .collect::<Vec<_>>()
            .join(" + ");
        let binding = legacy_json(&near, ".");
        assert!(
            binding.contains(r#""ok":true"#),
            "{}",
            &binding[..80.min(binding.len())]
        );

        let past = std::iter::repeat_n("x", 5000)
            .collect::<Vec<_>>()
            .join(" + ");
        let reply: Value = serde_json::from_str(&legacy_json(&past, ".")).unwrap();
        assert_eq!(reply["ok"], false);
        assert_eq!(reply["error"]["category"], "recursion_limit");
    }
}
