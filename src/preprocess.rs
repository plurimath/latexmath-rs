//! The stage's LaTeX preprocessing contract; text/mbox groups retain caller bytes.
use std::collections::HashMap;
fn groups(text: &str) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut pos = 0;
    while pos < text.len() {
        let a = text[pos..].find("\\text{").map(|i| pos + i);
        let b = text[pos..].find("\\mbox{").map(|i| pos + i);
        let start = match (a, b) {
            (Some(a), Some(b)) => a.min(b),
            (Some(a), None) | (None, Some(a)) => a,
            _ => break,
        };
        let body = start + 6;
        let Some(close) = text[body..].find('}').map(|i| body + i) else {
            break;
        };
        if close == body {
            pos = start + 1;
        } else {
            ranges.push((start, close + 1));
            pos = close + 1;
        }
    }
    ranges
}
pub(super) fn decode(input: &str) -> String {
    let entities: HashMap<String, String> =
        serde_json::from_str(include_str!("../artifacts/html4-entities.json"))
            .expect("embedded HTML4 entities");
    let mut out = String::new();
    let mut pos = 0;
    while let Some(start) = input[pos..].find('&').map(|i| pos + i) {
        out.push_str(&input[pos..start]);
        let Some(end) = input[start..].find(';').map(|i| start + i) else {
            out.push_str(&input[start..]);
            return out;
        };
        let key = &input[start + 1..end];
        let scalar = if let Some(hex) = key.strip_prefix("#x").or_else(|| key.strip_prefix("#X")) {
            u32::from_str_radix(hex, 16).ok()
        } else {
            key.strip_prefix('#').and_then(|n| n.parse().ok())
        };
        if let Some(c) = scalar.and_then(char::from_u32) {
            out.push(c);
            pos = end + 1;
        } else if let Some(s) = entities.get(key) {
            out.push_str(s);
            pos = end + 1;
        } else {
            out.push('&');
            pos = start + 1;
        }
    }
    out.push_str(&input[pos..]);
    out
}
/// \def\name{body} ... \name: the definition disappears and every use expands
/// to the body; a command name ends at the next non-letter (preprocessor.rb).
pub(crate) fn expand_def_macros(input: &str) -> String {
    let mut text = input.to_string();
    loop {
        let mut search = 0;
        let found = loop {
            match text[search..].find("\\def") {
                Some(i) => {
                    let at = search + i;
                    if let Some((name, body_start)) = def_head(&text, at) {
                        break Some((at, name, body_start));
                    }
                    search = at + 4;
                }
                None => break None,
            }
        };
        let Some((at, name, body_start)) = found else {
            break;
        };
        let bytes = text.as_bytes();
        let mut depth = 1usize;
        let mut pos = body_start;
        while pos < bytes.len() && depth > 0 {
            match bytes[pos] {
                b'{' => depth += 1,
                b'}' => depth -= 1,
                _ => {}
            }
            pos += 1;
        }
        let body = text[body_start..pos.saturating_sub(1)].to_string();
        text.replace_range(at..pos, "");
        text = replace_uses(&text, &name, &body);
    }
    text
}

/// The head of a \def at +at+: `\def \name [n] {`, mirroring the stage's
/// /\\def\s*\\([a-zA-Z@]+)\s*(?:\[\d\])?\s*\{/ (a letter right after \def
/// is another command, not a definition).
fn def_head(text: &str, at: usize) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let mut i = at + 4;
    if i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        return None;
    }
    while i < bytes.len() && (bytes[i] as char).is_whitespace() {
        i += 1;
    }
    if bytes.get(i) != Some(&b'\\') {
        return None;
    }
    i += 1;
    let name_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphabetic() || bytes[i] == b'@') {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = text[name_start..i].to_string();
    while i < bytes.len() && (bytes[i] as char).is_whitespace() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'[') {
        let close = text[i..].find(']').map(|c| i + c)?;
        if !text[i + 1..close].bytes().all(|b| b.is_ascii_digit()) || close == i + 1 {
            return None;
        }
        i = close + 1;
        while i < bytes.len() && (bytes[i] as char).is_whitespace() {
            i += 1;
        }
    }
    (bytes.get(i) == Some(&b'{')).then_some((name, i + 1))
}

/// Every `\name` not followed by a letter expands to the body.
fn replace_uses(text: &str, name: &str, body: &str) -> String {
    let needle = format!("\\{name}");
    let mut out = String::new();
    let mut pos = 0;
    while let Some(i) = text[pos..].find(&needle) {
        let at = pos + i;
        let after = at + needle.len();
        let bounded = text[after..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_ascii_alphabetic());
        if bounded {
            out.push_str(&text[pos..at]);
            out.push_str(body);
        } else {
            out.push_str(&text[pos..after]);
        }
        pos = after;
    }
    out.push_str(&text[pos..]);
    out
}

/// \verb<delim>...<delim> (and the starred \verb*) is verbatim text: it
/// reads as a \text group, which the space stripping protects.
pub(crate) fn verb_as_text(input: &str) -> String {
    let mut out = String::new();
    let mut pos = 0;
    while let Some(i) = input[pos..].find("\\verb") {
        let at = pos + i;
        let mut d = at + 5;
        if input[d..].starts_with('*') {
            d += 1;
        }
        let Some(delim) = input[d..].chars().next() else {
            break;
        };
        let after_delim = d + delim.len_utf8();
        let Some(close) = input[after_delim..].find(delim).map(|c| after_delim + c) else {
            break;
        };
        out.push_str(&input[pos..at]);
        out.push_str("\\text{");
        out.push_str(&input[after_delim..close]);
        out.push('}');
        pos = close + delim.len_utf8();
    }
    out.push_str(&input[pos..]);
    out
}

pub fn call(input: &str) -> String {
    let expanded = expand_def_macros(input);
    let input: &str = &verb_as_text(&expanded);
    let saved: Vec<&str> = groups(input).iter().map(|(a, b)| &input[*a..*b]).collect();
    let text: String = decode(input)
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | '\'' | '"' | '&') || !(' '..='~').contains(&c) {
                format!("&#x{:x};", c as u32)
            } else {
                c.to_string()
            }
        })
        .collect();
    let mut cleaned = String::new();
    let mut prev = None;
    for c in text.chars() {
        if c != ' ' || prev == Some('\\') {
            cleaned.push(c);
        }
        prev = Some(c);
    }
    let cleaned = cleaned
        // Ruby gsub("\\\\ ", "\\\\\\\\"): backslashes in a gsub replacement are escapes, so the
        // producer writes ONE escaped backslash pair ("\\\\"), not two (latexmath preprocessor.rb:70).
        .replace("\\\\ ", "\\\\")
        .replace("&#x26;", "&")
        .replace("&#x22;", "\"");
    let mut text = String::new();
    let mut pos = 0;
    while let Some(at) = cleaned[pos..].find("\\&#xa;").map(|i| pos + i) {
        text.push_str(&cleaned[pos..at]);
        if at == 0 || cleaned.as_bytes()[at - 1] != b'\\' {
            text.push_str("\\ ");
        } else {
            text.push_str("\\&#xa;");
        }
        pos = at + 6;
    }
    text.push_str(&cleaned[pos..]);
    let text = text.replace("&#xa;", "");
    let mut out = String::new();
    let mut pos = 0;
    for ((a, b), original) in groups(&text).into_iter().zip(saved) {
        out.push_str(&text[pos..a]);
        out.push_str(original);
        pos = b;
    }
    out.push_str(&text[pos..]);
    out
}

#[cfg(test)]
mod tests {
    use super::call;
    #[test]
    fn row_break_follows_ruby_gsub_replacement_semantics() {
        // Producer (latexmath 372e377 Preprocessor) output for the frozen stage rows.
        assert_eq!(
            call("\\begin{pmatrix} a \\\\ b \\end{pmatrix}"),
            "\\begin{pmatrix}a\\\\b\\end{pmatrix}"
        );
        assert_eq!(call("a \\\\ b"), "a\\\\b");
        assert_eq!(call("\\\\ "), "\\\\");
    }
}
