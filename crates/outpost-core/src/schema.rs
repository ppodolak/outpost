//! Schema by introspection, pruned to what outpost's operations reach
//! (ADR-0003). The repository is public: only that subset is committed, and
//! descriptions are dropped so internal comments never leave the server.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::{Error, Result};

pub const INTROSPECTION_QUERY: &str = r#"
query IntrospectionQuery {
  __schema {
    queryType { name } mutationType { name } subscriptionType { name }
    types { ...FullType }
    directives { name locations args { ...InputValue } }
  }
}
fragment FullType on __Type {
  kind name
  fields(includeDeprecated: true) { name args { ...InputValue } type { ...TypeRef } isDeprecated deprecationReason }
  inputFields { ...InputValue }
  interfaces { ...TypeRef }
  enumValues(includeDeprecated: true) { name isDeprecated deprecationReason }
  possibleTypes { ...TypeRef }
}
fragment InputValue on __InputValue { name type { ...TypeRef } defaultValue }
fragment TypeRef on __Type {
  kind name ofType { kind name ofType { kind name ofType { kind name ofType {
  kind name ofType { kind name ofType { kind name ofType { kind name } } } } } } }
}
"#;

const BUILTIN_SCALARS: [&str; 5] = ["String", "Int", "Float", "Boolean", "ID"];

/// Root field names used by the operations, keyed by "query" / "mutation" /
/// "subscription".
pub fn root_fields(sources: &[String]) -> Result<BTreeMap<&'static str, BTreeSet<String>>> {
    use graphql_parser::query::{Definition, OperationDefinition, Selection};
    let mut out: BTreeMap<&'static str, BTreeSet<String>> = BTreeMap::new();
    for src in sources {
        let doc = graphql_parser::parse_query::<String>(src)
            .map_err(|e| Error::Config(format!("invalid operation: {e}")))?;
        for def in doc.definitions {
            let Definition::Operation(op) = def else {
                continue;
            };
            let (kind, set) = match op {
                OperationDefinition::Query(q) => ("query", q.selection_set),
                OperationDefinition::SelectionSet(s) => ("query", s),
                OperationDefinition::Mutation(m) => ("mutation", m.selection_set),
                OperationDefinition::Subscription(s) => ("subscription", s.selection_set),
            };
            for item in set.items {
                // ponytail: root fields reached only through fragments are not followed; inline them.
                if let Selection::Field(f) = item {
                    out.entry(kind).or_default().insert(f.name);
                }
            }
        }
    }
    Ok(out)
}

fn named(type_ref: &Value) -> Option<&str> {
    let mut t = type_ref;
    while t.get("name").is_none_or(Value::is_null) {
        t = t.get("ofType")?;
    }
    t.get("name")?.as_str()
}

fn strip_descriptions(v: &mut Value) {
    match v {
        Value::Object(map) => {
            map.remove("description");
            map.values_mut().for_each(strip_descriptions);
        }
        Value::Array(items) => items.iter_mut().for_each(strip_descriptions),
        _ => {}
    }
}

/// `schema` is the `__schema` object; returns `{"data":{"__schema":…}}` as
/// graphql_client reads it.
pub fn prune(mut schema: Value, roots: &BTreeMap<&'static str, BTreeSet<String>>) -> Value {
    strip_descriptions(&mut schema);
    let root_names: BTreeMap<&str, String> = ["query", "mutation", "subscription"]
        .into_iter()
        .filter_map(|kind| {
            let name = schema.pointer(&format!("/{kind}Type/name"))?.as_str()?;
            Some((kind, name.to_owned()))
        })
        .collect();
    let roots_by_type: BTreeMap<String, BTreeSet<String>> = root_names
        .iter()
        .map(|(kind, name)| (name.clone(), roots.get(kind).cloned().unwrap_or_default()))
        .collect();

    let mut types: BTreeMap<String, Value> = schema["types"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| Some((t.get("name")?.as_str()?.to_owned(), t.clone())))
        .collect();

    // Root types keep only the fields the operations use.
    for (root, wanted) in &roots_by_type {
        if let Some(fields) = types
            .get_mut(root)
            .and_then(|t| t.get_mut("fields"))
            .and_then(Value::as_array_mut)
        {
            fields.retain(|f| f["name"].as_str().is_some_and(|n| wanted.contains(n)));
        }
    }

    let mut keep: BTreeSet<String> = BTreeSet::new();
    let mut queue: Vec<String> = roots_by_type.keys().cloned().collect();
    queue.extend(BUILTIN_SCALARS.map(str::to_owned));
    queue.extend(types.keys().filter(|n| n.starts_with("__")).cloned());
    while let Some(name) = queue.pop() {
        if !keep.insert(name.clone()) {
            continue;
        }
        let Some(t) = types.get(&name) else { continue };
        let mut refs: Vec<&Value> = Vec::new();
        for f in t["fields"].as_array().into_iter().flatten() {
            refs.push(&f["type"]);
            refs.extend(
                f["args"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|a| &a["type"]),
            );
        }
        for key in ["inputFields", "interfaces", "possibleTypes"] {
            for item in t[key].as_array().into_iter().flatten() {
                refs.push(item.get("type").unwrap_or(item));
            }
        }
        queue.extend(refs.into_iter().filter_map(named).map(str::to_owned));
    }
    // Directive arguments reference input types too.
    for d in schema["directives"].as_array().into_iter().flatten() {
        for a in d["args"].as_array().into_iter().flatten() {
            if let Some(n) = named(&a["type"]) {
                keep.insert(n.to_owned());
            }
        }
    }

    types.retain(|name, _| keep.contains(name));
    // Drop root types nobody uses, except the query type which GraphQL requires.
    for key in ["mutation", "subscription"] {
        if let Some(name) = root_names.get(key) {
            let empty = types
                .get(name)
                .and_then(|t| t["fields"].as_array())
                .is_none_or(Vec::is_empty);
            if empty {
                types.remove(name);
                schema[format!("{key}Type")] = Value::Null;
            }
        }
    }
    schema["types"] = Value::Array(types.into_values().collect());
    json!({ "data": { "__schema": schema } })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scalar(name: &str) -> Value {
        json!({"kind":"SCALAR","name":name,"description":"x"})
    }
    fn obj(name: &str, fields: Value) -> Value {
        json!({"kind":"OBJECT","name":name,"description":"internal note","fields":fields,"interfaces":[]})
    }
    fn field(name: &str, ty: &str) -> Value {
        json!({"name":name,"description":"secret","args":[],"type":{"kind":"NON_NULL","name":null,"ofType":{"kind":"OBJECT","name":ty}}})
    }

    #[test]
    fn keeps_only_reachable_types_and_drops_descriptions() {
        let schema = json!({
            "queryType": {"name":"Query"}, "mutationType": {"name":"Mutation"}, "subscriptionType": null,
            "directives": [],
            "types": [
                obj("Query", json!([field("me","User"), field("adminStats","Stats")])),
                obj("Mutation", json!([field("deleteAll","Stats")])),
                obj("User", json!([field("name","String")])),
                obj("Stats", json!([field("n","Int")])),
                scalar("String"), scalar("Int"), scalar("Boolean"),
            ]
        });
        let roots = root_fields(&["query Me { me { name } }".to_owned()]).unwrap();
        let out = prune(schema, &roots);
        let s = &out["data"]["__schema"];
        let names: BTreeSet<&str> = s["types"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains("Query") && names.contains("User") && names.contains("String"));
        assert!(
            !names.contains("Stats") && !names.contains("Mutation"),
            "{names:?}"
        );
        assert!(s["mutationType"].is_null());
        let query = s["types"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "Query")
            .unwrap();
        assert_eq!(query["fields"].as_array().unwrap().len(), 1);
        assert!(!out.to_string().contains("description"));
    }
}
