use serde_json::Value;
use std::collections::HashMap;

pub fn active_rows(rows: &[Value]) -> Vec<&Value> {
    let mut best: HashMap<String, (u64, String)> = HashMap::new();
    for row in rows {
        let id = row["id"].as_str().unwrap();
        if let Some((base, rev)) = id.rsplit_once("-r") {
            if !rev.is_empty() && rev.bytes().all(|b| b.is_ascii_digit()) {
                let ord: u64 = rev.parse().unwrap();
                if best.get(base).is_none_or(|(cur, _)| ord > *cur) {
                    best.insert(base.to_string(), (ord, id.to_string()));
                }
            }
        }
    }
    rows.iter()
        .filter(|row| {
            let id = row["id"].as_str().unwrap();
            let base = id
                .rsplit_once("-r")
                .filter(|(_, rev)| !rev.is_empty() && rev.bytes().all(|b| b.is_ascii_digit()))
                .map(|(b, _)| b)
                .unwrap_or(id);
            best.get(base)
                .map(|(_, winner)| winner == id)
                .unwrap_or(true)
        })
        .collect()
}
