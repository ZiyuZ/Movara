//! Report final differences by identity, including dependencies and generated objects.
use serde_json::{Value, json};
use std::collections::HashMap;

fn fields(before: &Value, after: &Value, skip: &[&str]) -> Vec<String> {
    let mut fields = Vec::new();
    for record in [before, after] {
        for key in record.as_object().into_iter().flat_map(|map| map.keys()) {
            if !skip.contains(&key.as_str())
                && before.get(key) != after.get(key)
                && !fields.contains(key)
            {
                fields.push(key.clone());
            }
        }
    }
    fields
}

fn update(kind: &str, id: &Value, before: &Value, after: &Value, fields: Vec<String>) -> Value {
    let mut values = json!({});
    for key in &fields {
        values[key] = json!({"before":before[key], "after":after[key]});
    }
    json!({"kind":kind, "id":id, "action":"set", "fields":fields, "values":values})
}

pub fn draft_changes(before: (&Value, &Value), after: (&Value, &Value)) -> Value {
    let mut changes = Vec::new();
    for (name, kinds, old, new) in [
        ("project", &["roads", "models"][..], before.0, after.0),
        (
            "scene",
            &["buildings", "trees", "plazas"][..],
            before.1,
            after.1,
        ),
    ] {
        let settings = fields(old, new, kinds);
        if !settings.is_empty() {
            changes.push(update(name, &json!(0), old, new, settings));
        }
        for kind in kinds {
            let records = old[kind].as_array().map(Vec::as_slice).unwrap_or_default();
            let mut index: HashMap<_, _> = records.iter().map(|v| (&v["id"], v)).collect();
            for record in new[kind].as_array().into_iter().flatten() {
                let id = &record["id"];
                match index.remove(id) {
                    None => changes.push(json!({"kind":kind,"id":id,"action":"add"})),
                    Some(original) if original != record => changes.push(update(
                        kind,
                        id,
                        original,
                        record,
                        fields(original, record, &[]),
                    )),
                    _ => {}
                }
            }
            for record in records {
                if index.contains_key(&record["id"]) {
                    changes.push(json!({"kind":kind,"id":record["id"],"action":"delete"}));
                }
            }
        }
    }
    Value::Array(changes)
}
