//! Schema sync (ADR-0003, ADR-0016): from Inbox's SDL file or live
//! introspection, pruned to what outpost's operations reach. The repository
//! is public, so only that subset is committed, without descriptions or
//! directives.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use graphql_parser::schema::{Definition, Document, Type, TypeDefinition};
use serde_json::Value;

use crate::{Error, Result};

pub const INTROSPECTION_QUERY: &str = r#"
query IntrospectionQuery {
  __schema {
    queryType { name } mutationType { name } subscriptionType { name }
    types { ...FullType }
  }
}
fragment FullType on __Type {
  kind name
  fields(includeDeprecated: true) { name args { ...InputValue } type { ...TypeRef } }
  inputFields { ...InputValue }
  interfaces { ...TypeRef }
  enumValues(includeDeprecated: true) { name }
  possibleTypes { ...TypeRef }
}
fragment InputValue on __InputValue { name type { ...TypeRef } defaultValue }
fragment TypeRef on __Type {
  kind name ofType { kind name ofType { kind name ofType { kind name ofType {
  kind name ofType { kind name ofType { kind name ofType { kind name } } } } } } }
}
"#;

/// The schema this build's operations were checked against (ADR-0016).
const COMMITTED: &str = include_str!("../../../graphql/schema.graphql");

/// Short fingerprint of the committed schema, shown by `outpost --version`.
pub fn committed_hash() -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(COMMITTED.as_bytes())
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

const BUILTIN_SCALARS: [&str; 5] = ["String", "Int", "Float", "Boolean", "ID"];

fn named<'a>(t: &'a Type<'static, String>) -> &'a str {
    match t {
        Type::NamedType(n) => n,
        Type::ListType(inner) | Type::NonNullType(inner) => named(inner),
    }
}

fn type_name(t: &TypeDefinition<'static, String>) -> String {
    match t {
        TypeDefinition::Scalar(x) => x.name.clone(),
        TypeDefinition::Object(x) => x.name.clone(),
        TypeDefinition::Interface(x) => x.name.clone(),
        TypeDefinition::Union(x) => x.name.clone(),
        TypeDefinition::Enum(x) => x.name.clone(),
        TypeDefinition::InputObject(x) => x.name.clone(),
    }
}

type Fields = [graphql_parser::schema::Field<'static, String>];

fn strip_fields(fs: &mut Fields) {
    for f in fs {
        f.description = None;
        f.directives.clear();
        for a in &mut f.arguments {
            a.description = None;
            a.directives.clear();
        }
    }
}

/// Removes descriptions and directive usages everywhere.
fn strip(t: &mut TypeDefinition<'static, String>) {
    match t {
        TypeDefinition::Scalar(x) => {
            x.description = None;
            x.directives.clear();
        }
        TypeDefinition::Object(x) => {
            x.description = None;
            x.directives.clear();
            strip_fields(&mut x.fields);
        }
        TypeDefinition::Interface(x) => {
            x.description = None;
            x.directives.clear();
            strip_fields(&mut x.fields);
        }
        TypeDefinition::Union(x) => {
            x.description = None;
            x.directives.clear();
        }
        TypeDefinition::Enum(x) => {
            x.description = None;
            x.directives.clear();
            for v in &mut x.values {
                v.description = None;
                v.directives.clear();
            }
        }
        TypeDefinition::InputObject(x) => {
            x.description = None;
            x.directives.clear();
            for f in &mut x.fields {
                f.description = None;
                f.directives.clear();
            }
        }
    }
}

/// What the operations use: fields per object/interface type, and whole
/// types (inputs, enums, scalars, unions, fragment targets).
#[derive(Default)]
struct Usage {
    fields: HashMap<String, BTreeSet<String>>,
    types: BTreeSet<String>,
}

impl Usage {
    /// Marks a type used whole, with everything an input type contains.
    fn need(&mut self, name: &str, types: &HashMap<String, TypeDefinition<'static, String>>) {
        if !self.types.insert(name.to_owned()) {
            return;
        }
        if let Some(TypeDefinition::InputObject(i)) = types.get(name) {
            for f in &i.fields {
                self.need(named(&f.value_type), types);
            }
        }
    }
}

fn find_field<'a>(
    t: &'a TypeDefinition<'static, String>,
    name: &str,
) -> Option<&'a graphql_parser::schema::Field<'static, String>> {
    match t {
        TypeDefinition::Object(o) => o.fields.iter().find(|f| f.name == name),
        TypeDefinition::Interface(i) => i.fields.iter().find(|f| f.name == name),
        _ => None,
    }
}

fn walk(
    set: &graphql_parser::query::SelectionSet<'static, String>,
    parent: &str,
    types: &HashMap<String, TypeDefinition<'static, String>>,
    fragments: &HashMap<String, graphql_parser::query::FragmentDefinition<'static, String>>,
    usage: &mut Usage,
) -> Result<()> {
    use graphql_parser::query::{Selection, TypeCondition};
    usage.need(parent, types);
    for item in &set.items {
        match item {
            Selection::Field(f) if f.name == "__typename" => {}
            Selection::Field(f) => {
                let def = types
                    .get(parent)
                    .and_then(|t| find_field(t, &f.name))
                    .ok_or_else(|| {
                        Error::Config(format!("`{parent}.{}` is not in the schema", f.name))
                    })?;
                usage
                    .fields
                    .entry(parent.to_owned())
                    .or_default()
                    .insert(f.name.clone());
                for a in &def.arguments {
                    usage.need(named(&a.value_type), types);
                }
                let child = named(&def.field_type).to_owned();
                usage.need(&child, types);
                walk(&f.selection_set, &child, types, fragments, usage)?;
            }
            Selection::InlineFragment(i) => {
                let target = match &i.type_condition {
                    Some(TypeCondition::On(t)) => t.clone(),
                    None => parent.to_owned(),
                };
                walk(&i.selection_set, &target, types, fragments, usage)?;
            }
            Selection::FragmentSpread(s) => {
                let frag = fragments.get(&s.fragment_name).ok_or_else(|| {
                    Error::Config(format!("unknown fragment {}", s.fragment_name))
                })?;
                let TypeCondition::On(target) = &frag.type_condition;
                walk(&frag.selection_set, target, types, fragments, usage)?;
            }
        }
    }
    Ok(())
}

/// Prunes an SDL schema to what `operations` select: object and interface
/// types keep only selected fields; inputs, enums and scalars they use stay
/// whole. Prints SDL without descriptions or directives.
pub fn prune_sdl(sdl: &str, operations: &[String]) -> Result<String> {
    use graphql_parser::query::{Definition as Q, OperationDefinition as Op};
    let doc = graphql_parser::parse_schema::<String>(sdl)
        .map_err(|e| Error::Config(format!("invalid schema: {e}")))?
        .into_static();

    let mut root_names: BTreeMap<&'static str, String> = [
        ("query", "Query"),
        ("mutation", "Mutation"),
        ("subscription", "Subscription"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_owned()))
    .collect();
    let mut types: HashMap<String, TypeDefinition<'static, String>> = HashMap::new();
    for def in doc.definitions {
        match def {
            Definition::SchemaDefinition(s) => {
                for (k, v) in [
                    ("query", s.query),
                    ("mutation", s.mutation),
                    ("subscription", s.subscription),
                ] {
                    if let Some(v) = v {
                        root_names.insert(k, v);
                    }
                }
            }
            Definition::TypeDefinition(t) => {
                types.insert(type_name(&t), t);
            }
            Definition::TypeExtension(_) => {
                return Err(Error::Config(
                    "type extensions are not supported; merge them first".into(),
                ));
            }
            Definition::DirectiveDefinition(_) => {}
        }
    }

    let mut usage = Usage::default();
    usage.need(&root_names["query"], &types);
    for src in operations {
        let doc = graphql_parser::parse_query::<String>(src)
            .map_err(|e| Error::Config(format!("invalid operation: {e}")))?
            .into_static();
        let fragments: HashMap<_, _> = doc
            .definitions
            .iter()
            .filter_map(|d| match d {
                Q::Fragment(f) => Some((f.name.clone(), f.clone())),
                Q::Operation(_) => None,
            })
            .collect();
        for def in &doc.definitions {
            let Q::Operation(op) = def else { continue };
            let (kind, vars, set) = match op {
                Op::Query(q) => ("query", &q.variable_definitions, &q.selection_set),
                Op::SelectionSet(s) => ("query", &Vec::new(), s),
                Op::Mutation(m) => ("mutation", &m.variable_definitions, &m.selection_set),
                Op::Subscription(s) => ("subscription", &s.variable_definitions, &s.selection_set),
            };
            for v in vars {
                usage.need(query_named(&v.var_type), &types);
            }
            walk(
                set,
                &root_names[kind].clone(),
                &types,
                &fragments,
                &mut usage,
            )?;
        }
    }

    let mut out = Document {
        definitions: Vec::new(),
    };
    for name in &usage.types {
        let Some(t) = types.get(name) else { continue };
        if BUILTIN_SCALARS.contains(&name.as_str()) {
            continue;
        }
        let mut t = t.clone();
        let used = usage.fields.get(name).cloned().unwrap_or_default();
        match &mut t {
            TypeDefinition::Object(o) => {
                o.fields.retain(|f| used.contains(&f.name));
                o.implements_interfaces.retain(|i| usage.types.contains(i));
                if o.fields.is_empty() && name != &root_names["query"] {
                    continue;
                }
            }
            TypeDefinition::Interface(i) => {
                i.fields.retain(|f| used.contains(&f.name));
                i.implements_interfaces.retain(|x| usage.types.contains(x));
            }
            // ponytail: unions keep only members the operations select; fine for `Error | X` results, revisit if a union member can arrive unselected.
            TypeDefinition::Union(u) => u.types.retain(|m| usage.fields.contains_key(m)),
            _ => {}
        }
        strip(&mut t);
        out.definitions.push(Definition::TypeDefinition(t));
    }
    Ok(format!("{out}"))
}

fn query_named<'a>(t: &'a graphql_parser::query::Type<'static, String>) -> &'a str {
    use graphql_parser::query::Type as T;
    match t {
        T::NamedType(n) => n,
        T::ListType(inner) | T::NonNullType(inner) => query_named(inner),
    }
}

// ---- Introspection → SDL ---------------------------------------------------

fn type_ref(t: &Value) -> String {
    match t["kind"].as_str() {
        Some("NON_NULL") => format!("{}!", type_ref(&t["ofType"])),
        Some("LIST") => format!("[{}]", type_ref(&t["ofType"])),
        _ => t["name"].as_str().unwrap_or("Unknown").to_owned(),
    }
}

fn input_values(list: &Value) -> Vec<String> {
    list.as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let default = a["defaultValue"]
                .as_str()
                .map(|d| format!(" = {d}"))
                .unwrap_or_default();
            format!(
                "{}: {}{default}",
                a["name"].as_str().unwrap_or(""),
                type_ref(&a["type"])
            )
        })
        .collect()
}

/// Prints an introspection `__schema` object as SDL.
pub fn introspection_to_sdl(schema: &Value) -> String {
    let mut out = String::new();
    let root = |k: &str| {
        schema
            .pointer(&format!("/{k}Type/name"))
            .and_then(Value::as_str)
    };
    let (q, m, s) = (root("query"), root("mutation"), root("subscription"));
    if q.is_some_and(|q| q != "Query")
        || m.is_some_and(|m| m != "Mutation")
        || s.is_some_and(|s| s != "Subscription")
    {
        out.push_str("schema {\n");
        for (k, v) in [("query", q), ("mutation", m), ("subscription", s)] {
            if let Some(v) = v {
                out.push_str(&format!("  {k}: {v}\n"));
            }
        }
        out.push_str("}\n\n");
    }
    for t in schema["types"].as_array().into_iter().flatten() {
        let name = t["name"].as_str().unwrap_or("");
        if name.starts_with("__") || BUILTIN_SCALARS.contains(&name) {
            continue;
        }
        let names = |key: &str, sep: &str| -> String {
            t[key]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(sep)
        };
        match t["kind"].as_str() {
            Some("SCALAR") => out.push_str(&format!("scalar {name}\n\n")),
            Some(kind @ ("OBJECT" | "INTERFACE")) => {
                let kw = if kind == "OBJECT" {
                    "type"
                } else {
                    "interface"
                };
                let ifaces = names("interfaces", " & ");
                let implements = if ifaces.is_empty() {
                    String::new()
                } else {
                    format!(" implements {ifaces}")
                };
                let fields: String = t["fields"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|f| {
                        let args = input_values(&f["args"]);
                        let args = if args.is_empty() {
                            String::new()
                        } else {
                            format!("({})", args.join(", "))
                        };
                        format!(
                            "  {}{args}: {}\n",
                            f["name"].as_str().unwrap_or(""),
                            type_ref(&f["type"])
                        )
                    })
                    .collect();
                out.push_str(&format!("{kw} {name}{implements} {{\n{fields}}}\n\n"));
            }
            Some("UNION") => out.push_str(&format!(
                "union {name} = {}\n\n",
                names("possibleTypes", " | ")
            )),
            Some("ENUM") => {
                let values: String = names("enumValues", "\n  ");
                out.push_str(&format!("enum {name} {{\n  {values}\n}}\n\n"));
            }
            Some("INPUT_OBJECT") => {
                let fields: String = input_values(&t["inputFields"])
                    .into_iter()
                    .map(|f| format!("  {f}\n"))
                    .collect();
                out.push_str(&format!("input {name} {{\n{fields}}}\n\n"));
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SDL: &str = r#"
"""Root"""
type Query {
  "who am i"
  me: UserResult
  adminStats: Stats
}
type Mutation { deleteAll: Stats }
union UserResult = User | Error
type User implements Node { id: ID! name: String role: Role @deprecated(reason: "x") }
interface Node { id: ID! }
type Error { errorCode: String }
enum Role { ADMIN MEMBER }
type Stats { n: Int }
scalar Upload
"#;

    #[test]
    fn keeps_only_reachable_types_without_descriptions() {
        let ops = [
            "query Me { me { ... on User { name role } ... on Error { errorCode } } }".to_owned(),
        ];
        let out = prune_sdl(SDL, &ops).unwrap();
        for kept in [
            "type Query",
            "union UserResult = User | Error",
            "type User",
            "name: String",
            "role: Role",
            "type Error",
            "enum Role",
        ] {
            assert!(out.contains(kept), "missing {kept}:\n{out}");
        }
        // Unselected fields, types and the interface (no field of it selected) are gone.
        for dropped in [
            "Stats",
            "Mutation",
            "Upload",
            "adminStats",
            "who am i",
            "Root",
            "@deprecated",
            "id: ID!",
            "Node",
        ] {
            assert!(!out.contains(dropped), "{dropped} leaked:\n{out}");
        }
        graphql_parser::parse_schema::<String>(&out).unwrap();
    }

    #[test]
    fn introspection_round_trips_through_sdl() {
        let schema = serde_json::json!({
            "queryType": {"name": "Query"}, "mutationType": null, "subscriptionType": null,
            "types": [
                {"kind": "OBJECT", "name": "Query", "interfaces": [], "fields": [
                    {"name": "user", "args": [{"name": "id", "type": {"kind": "NON_NULL", "ofType": {"kind": "SCALAR", "name": "ID"}}, "defaultValue": null}],
                     "type": {"kind": "OBJECT", "name": "User"}}]},
                {"kind": "OBJECT", "name": "User", "interfaces": [], "fields": [
                    {"name": "tags", "args": [], "type": {"kind": "LIST", "ofType": {"kind": "NON_NULL", "ofType": {"kind": "SCALAR", "name": "String"}}}}]},
                {"kind": "ENUM", "name": "Role", "enumValues": [{"name": "ADMIN"}]},
                {"kind": "SCALAR", "name": "String"},
                {"kind": "OBJECT", "name": "__Type", "fields": []}
            ]
        });
        let sdl = introspection_to_sdl(&schema);
        assert!(sdl.contains("user(id: ID!): User"), "{sdl}");
        assert!(sdl.contains("tags: [String!]"), "{sdl}");
        assert!(
            !sdl.contains("__Type") && !sdl.contains("scalar String"),
            "{sdl}"
        );
        let pruned = prune_sdl(&sdl, &["{ user(id: \"1\") { tags } }".to_owned()]).unwrap();
        assert!(
            pruned.contains("type User") && !pruned.contains("Role"),
            "{pruned}"
        );
    }
}

#[cfg(test)]
mod unknown_field {
    #[test]
    fn selecting_a_missing_field_names_it() {
        let err = super::prune_sdl("type Query { a: Int }", &["{ b }".to_owned()])
            .unwrap_err()
            .to_string();
        assert!(err.contains("Query.b"), "{err}");
    }
}
