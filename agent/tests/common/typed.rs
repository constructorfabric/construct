//! Checks an object of the phone sync against the schema of its GTS type.

use construct_agent::phone::types::SyncedV1;
use gts::GtsSchema;
use serde_json::{Value, json};

/// The first thing that is wrong with `object` for its type, whose own schema is `schema`.
#[must_use]
pub fn wrong_with(schema: &Value, object: &Value) -> Option<String> {
    let mut own = schema.clone();
    own["allOf"]
        .as_array_mut()
        .unwrap()
        .retain(|part| part.get("$ref").is_none());
    for key in ["$id", "$schema"] {
        own.as_object_mut().unwrap().remove(key);
    }
    let base = SyncedV1::<()>::gts_schema_with_refs();
    let whole = json!({"allOf": [base, own]});
    let validator = jsonschema::draft7::new(&whole).unwrap();
    let error = validator.iter_errors(object).next()?;
    Some(format!("{}: {}", error.instance_path(), error.masked()))
}
