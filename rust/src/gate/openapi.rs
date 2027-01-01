//! Seerr checks every /api/v1 request against its API description
//! (seerr-api.yml) before a route sees it, with express-openapi-validator 5
//! and Ajv. This reads the same file and makes the same checks in the same
//! order, fills in the same defaults, and words its answers the same way.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Map, Value};

use super::js;

const SPEC_TEXT: &str = include_str!("../../../seerr-api.yml");
pub const BASE: &str = "/api/v1";

pub struct Spec {
    pub doc: Value,
    routes: Vec<Route>,
}

/// A route and its parameters, decoded
pub type Found<'a> = (&'a Route, Vec<(String, String)>);

pub struct Route {
    /// As written in the description: /movie/{movieId}
    pub template: String,
    /// As Express writes it: /api/v1/movie/:movieId
    pub express: String,
    regex: Regex,
    keys: Vec<String>,
}

pub static SPEC: LazyLock<Spec> = LazyLock::new(|| Spec::load(SPEC_TEXT));

impl Spec {
    fn load(text: &str) -> Spec {
        let mut doc: Value = serde_yaml::from_str(text).expect("seerr-api.yml is valid YAML");
        drop_read_only_required(&mut doc);
        let mut routes = Vec::new();
        let braces = Regex::new(r"\{([^}]+)\}").unwrap();
        if let Some(paths) = doc["paths"].as_object() {
            for template in paths.keys() {
                let express = format!("{BASE}{}", braces.replace_all(template, ":$1"));
                let mut pattern = String::from("(?i)^");
                let mut keys = Vec::new();
                for (i, part) in express.split('/').enumerate() {
                    if i > 0 {
                        pattern.push('/');
                    }
                    if let Some(name) = part.strip_prefix(':') {
                        keys.push(name.to_string());
                        pattern.push_str("([^/]+?)");
                    } else {
                        pattern.push_str(&regex::escape(part));
                    }
                }
                pattern.push_str("(?:/)?$");
                routes.push(Route {
                    template: template.clone(),
                    express,
                    regex: Regex::new(&pattern).expect("route pattern"),
                    keys,
                });
            }
        }
        // Most specific first, as the validator sorts them: static parts before
        // parameters, and longer paths before the paths they start with
        routes.sort_by_cached_key(|r| format!("{}\u{10FFFF}", r.express.replace("/:", "/~")));
        Spec { doc, routes }
    }

    /// The route a path belongs to, with its parameters decoded. Err when a
    /// parameter has a broken escape.
    pub fn find(&self, path: &str) -> Result<Option<Found<'_>>, ()> {
        for route in &self.routes {
            if let Some(caps) = route.regex.captures(path) {
                let mut params = Vec::new();
                for (i, key) in route.keys.iter().enumerate() {
                    let raw = caps.get(i + 1).map(|m| m.as_str()).unwrap_or("");
                    params.push((key.clone(), js::decode_uri_component(raw).ok_or(())?));
                }
                return Ok(Some((route, params)));
            }
        }
        Ok(None)
    }

    pub fn operation(&self, route: &Route, method: &str) -> Option<&Value> {
        self.doc["paths"][&route.template].get(method.to_lowercase())
    }

    /// Follows "$ref": "#/components/schemas/X"
    pub fn resolve<'a>(&'a self, schema: &'a Value) -> &'a Value {
        let mut current = schema;
        for _ in 0..16 {
            match current.get("$ref").and_then(Value::as_str) {
                Some(r) => {
                    current = self
                        .doc
                        .pointer(r.trim_start_matches('#'))
                        .unwrap_or(&Value::Null)
                }
                None => break,
            }
        }
        current
    }
}

/// The validator takes read-only properties out of "required" for requests
fn drop_read_only_required(value: &mut Value) {
    match value {
        Value::Object(map) => {
            let composite = ["allOf", "oneOf", "anyOf"]
                .iter()
                .any(|k| map.contains_key(*k));
            let array_items =
                map.get("type") == Some(&Value::from("array")) && map.contains_key("items");
            if !composite
                && !array_items
                && let (Some(Value::Object(props)), Some(Value::Array(required))) =
                    (map.get("properties").cloned(), map.get_mut("required"))
            {
                required.retain(|r| {
                    !r.as_str()
                        .and_then(|name| props.get(name))
                        .is_some_and(|p| p.get("readOnly") == Some(&Value::Bool(true)))
                });
                if required.is_empty() {
                    map.shift_remove("required");
                }
            }
            for v in map.values_mut() {
                drop_read_only_required(v);
            }
        }
        Value::Array(list) => list.iter_mut().for_each(drop_read_only_required),
        _ => {}
    }
}

/// One problem Ajv found
#[derive(Debug, Clone)]
pub struct Issue {
    /// Where the value is, as Ajv's instancePath
    pub instance: String,
    /// The path in the answer: the missing property's own path for "required"
    pub path: String,
    pub keyword: &'static str,
    pub message: String,
}

/// Ajv with Seerr's options: stops at the first problem, fills in defaults,
/// and (for parameters only) turns text into the type asked for
pub struct Checker<'a> {
    spec: &'a Spec,
    coerce: bool,
    pub issues: Vec<Issue>,
}

const UNTYPED: [&str; 9] = [
    "$ref", "const", "enum", "not", "anyOf", "oneOf", "allOf", "if", "readOnly",
];
const NUMBER_RULES: [&str; 6] = [
    "maximum",
    "minimum",
    "exclusiveMaximum",
    "exclusiveMinimum",
    "multipleOf",
    "format",
];
const STRING_RULES: [&str; 4] = ["maxLength", "minLength", "pattern", "format"];
const ARRAY_RULES: [&str; 6] = [
    "maxItems",
    "minItems",
    "uniqueItems",
    "additionalItems",
    "items",
    "contains",
];
const OBJECT_RULES: [&str; 8] = [
    "maxProperties",
    "minProperties",
    "required",
    "dependencies",
    "propertyNames",
    "additionalProperties",
    "properties",
    "patternProperties",
];

fn has_any(schema: &Value, keys: &[&str]) -> bool {
    keys.iter().any(|k| schema.get(*k).is_some())
}

fn rules_for(group: &str) -> &'static [&'static str] {
    match group {
        "number" => &NUMBER_RULES,
        "string" => &STRING_RULES,
        "array" => &ARRAY_RULES,
        "object" => &OBJECT_RULES,
        _ => &[],
    }
}

fn is_type(t: &str, data: &Value) -> bool {
    match t {
        "null" => data.is_null(),
        "boolean" => data.is_boolean(),
        "string" => data.is_string(),
        "array" => data.is_array(),
        "object" => data.is_object(),
        "number" => data.is_number(),
        "integer" => data.as_f64().is_some_and(|n| n.fract() == 0.0),
        _ => true,
    }
}

fn number_text(v: &Value) -> String {
    js::string_of(v)
}

impl<'a> Checker<'a> {
    pub fn new(spec: &'a Spec, coerce: bool) -> Self {
        Checker {
            spec,
            coerce,
            issues: Vec::new(),
        }
    }

    fn issue(&mut self, instance: &str, keyword: &'static str, message: String) {
        self.issues.push(Issue {
            instance: instance.to_string(),
            path: instance.to_string(),
            keyword,
            message,
        });
    }

    fn type_issue(&mut self, schema: &Value, path: &str) {
        let t = match &schema["type"] {
            Value::Array(l) => l.iter().map(js::string_of).collect::<Vec<_>>().join(","),
            other => js::string_of(other),
        };
        self.issue(path, "type", format!("must be {t}"));
    }

    fn coerce_to(&self, t: &str, data: &Value) -> Option<Value> {
        match t {
            "string" => match data {
                Value::Number(_) | Value::Bool(_) => Some(Value::String(js::string_of(data))),
                Value::Null => Some(Value::String(String::new())),
                _ => None,
            },
            "number" | "integer" => {
                let n = match data {
                    Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
                    Value::Null => Some(0.0),
                    Value::String(s) if !s.is_empty() => {
                        Some(js::to_number(s)).filter(|n| !n.is_nan())
                    }
                    _ => None,
                }?;
                if !n.is_finite() || (t == "integer" && n.fract() != 0.0) {
                    return None;
                }
                Some(js::number_value(n))
            }
            "boolean" => match data {
                Value::String(s) if s == "false" => Some(Value::Bool(false)),
                Value::String(s) if s == "true" => Some(Value::Bool(true)),
                Value::Number(n) if n.as_f64() == Some(0.0) => Some(Value::Bool(false)),
                Value::Number(n) if n.as_f64() == Some(1.0) => Some(Value::Bool(true)),
                Value::Null => Some(Value::Bool(false)),
                _ => None,
            },
            "null" => match data {
                Value::String(s) if s.is_empty() => Some(Value::Null),
                Value::Number(n) if n.as_f64() == Some(0.0) => Some(Value::Null),
                Value::Bool(false) => Some(Value::Null),
                _ => None,
            },
            _ => None,
        }
    }

    /// Checks data against a schema; false when it does not pass
    pub fn check(&mut self, schema: &Value, data: &mut Value, path: &str, composite: bool) -> bool {
        let start = self.issues.len();
        if !schema.is_object() {
            return true;
        }
        let mut types: Vec<String> = match &schema["type"] {
            Value::String(s) => vec![s.clone()],
            Value::Array(l) => l
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            _ => vec![],
        };
        if schema["nullable"] == Value::Bool(true)
            && !types.is_empty()
            && !types.iter().any(|t| t == "null")
        {
            types.push("null".into());
        }
        let coerce_to: Vec<String> = if self.coerce {
            types
                .iter()
                .filter(|t| {
                    ["string", "number", "integer", "boolean", "null"].contains(&t.as_str())
                })
                .cloned()
                .collect()
        } else {
            vec![]
        };
        let rules_for_single = types.len() == 1 && has_any(schema, rules_for(&types[0]));
        let check_types = !types.is_empty() && !(coerce_to.is_empty() && rules_for_single);
        if check_types && !types.iter().any(|t| is_type(t, data)) {
            match coerce_to.iter().find_map(|t| self.coerce_to(t, data)) {
                Some(v) => *data = v,
                None => self.type_issue(schema, path),
            }
        }
        let type_errors = !check_types;

        if has_any(schema, &UNTYPED) {
            self.untyped(schema, data, path, composite);
            if self.issues.len() > start {
                return false;
            }
        }
        for group in ["number", "string", "array", "object"] {
            if !has_any(schema, rules_for(group)) {
                continue;
            }
            if is_type(group, data) {
                match group {
                    "number" => self.number(schema, data, path),
                    "string" => self.string(schema, data, path),
                    "array" => self.array(schema, data, path, composite),
                    _ => self.object(schema, data, path, composite),
                };
            } else if type_errors && types.len() == 1 && types[0] == group {
                self.type_issue(schema, path);
            }
            if self.issues.len() > start {
                return false;
            }
        }
        self.issues.len() == start
    }

    fn untyped(&mut self, schema: &Value, data: &mut Value, path: &str, composite: bool) {
        if let Some(r) = schema.get("$ref").and_then(Value::as_str) {
            let target = self
                .spec
                .doc
                .pointer(r.trim_start_matches('#'))
                .cloned()
                .unwrap_or(Value::Null);
            if !self.check(&target, data, path, composite) {
                return;
            }
        }
        if let Some(c) = schema.get("const")
            && c != data
        {
            self.issue(path, "const", "must be equal to constant".into());
            return;
        }
        if let Some(Value::Array(allowed)) = schema.get("enum")
            && !allowed.iter().any(|v| v == data)
        {
            let list = allowed
                .iter()
                .map(|v| {
                    if v.is_null() {
                        String::new()
                    } else {
                        js::string_of(v)
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            self.issue(
                path,
                "enum",
                format!("must be equal to one of the allowed values: {list}"),
            );
            return;
        }
        if let Some(not) = schema.get("not") {
            let before = self.issues.len();
            let passed = self.check(not, data, path, true);
            self.issues.truncate(before);
            if passed {
                self.issue(path, "not", "must NOT be valid".into());
                return;
            }
        }
        if let Some(Value::Array(branches)) = schema.get("anyOf") {
            let before = self.issues.len();
            let mut passed = false;
            for b in branches {
                if self.check(b, data, path, true) {
                    passed = true;
                    break;
                }
            }
            if passed {
                self.issues.truncate(before);
            } else {
                self.issue(path, "anyOf", "must match a schema in anyOf".into());
                return;
            }
        }
        if let Some(Value::Array(branches)) = schema.get("oneOf") {
            let before = self.issues.len();
            let mut passing = 0;
            for b in branches {
                if self.check(b, data, path, true) {
                    passing += 1;
                    if passing > 1 {
                        break;
                    }
                }
            }
            if passing == 1 {
                self.issues.truncate(before);
            } else {
                self.issue(
                    path,
                    "oneOf",
                    "must match exactly one schema in oneOf".into(),
                );
                return;
            }
        }
        if let Some(Value::Array(parts)) = schema.get("allOf") {
            for p in parts {
                if !self.check(p, data, path, composite) {
                    return;
                }
            }
        }
        if schema.get("readOnly") == Some(&Value::Bool(true)) && !data.is_null() {
            self.issue(path, "readOnly", "is read-only".into());
        }
    }

    fn number(&mut self, schema: &Value, data: &Value, path: &str) {
        let n = data.as_f64().unwrap_or(0.0);
        if let Some(max) = schema.get("maximum").and_then(Value::as_f64) {
            let exclusive = schema["exclusiveMaximum"] == Value::Bool(true);
            if (exclusive && n >= max) || (!exclusive && n > max) {
                let op = if exclusive { "<" } else { "<=" };
                self.issue(
                    path,
                    "maximum",
                    format!("must be {op} {}", number_text(&schema["maximum"])),
                );
                return;
            }
        }
        if let Some(min) = schema.get("minimum").and_then(Value::as_f64) {
            let exclusive = schema["exclusiveMinimum"] == Value::Bool(true);
            if (exclusive && n <= min) || (!exclusive && n < min) {
                let op = if exclusive { ">" } else { ">=" };
                self.issue(
                    path,
                    "minimum",
                    format!("must be {op} {}", number_text(&schema["minimum"])),
                );
                return;
            }
        }
        if let Some(m) = schema.get("multipleOf").and_then(Value::as_f64)
            && m != 0.0
            && (n / m).fract() != 0.0
        {
            self.issue(
                path,
                "multipleOf",
                format!("must be multiple of {}", number_text(&schema["multipleOf"])),
            );
        }
    }

    fn string(&mut self, schema: &Value, data: &Value, path: &str) {
        let s = data.as_str().unwrap_or("");
        let len = s.chars().count() as f64;
        if let Some(max) = schema.get("maxLength").and_then(Value::as_f64)
            && len > max
        {
            self.issue(
                path,
                "maxLength",
                format!(
                    "must NOT have more than {} characters",
                    number_text(&schema["maxLength"])
                ),
            );
            return;
        }
        if let Some(min) = schema.get("minLength").and_then(Value::as_f64)
            && len < min
        {
            self.issue(
                path,
                "minLength",
                format!(
                    "must NOT have fewer than {} characters",
                    number_text(&schema["minLength"])
                ),
            );
            return;
        }
        if let Some(p) = schema.get("pattern").and_then(Value::as_str)
            && let Ok(re) = Regex::new(p)
            && !re.is_match(s)
        {
            self.issue(path, "pattern", format!("must match pattern \"{p}\""));
            return;
        }
        if let Some(f) = schema.get("format").and_then(Value::as_str)
            && !format_ok(f, s)
        {
            self.issue(path, "format", format!("must match format \"{f}\""));
        }
    }

    fn array(&mut self, schema: &Value, data: &mut Value, path: &str, composite: bool) {
        let len = data.as_array().map(Vec::len).unwrap_or(0) as f64;
        if let Some(max) = schema.get("maxItems").and_then(Value::as_f64)
            && len > max
        {
            self.issue(
                path,
                "maxItems",
                format!(
                    "must NOT have more than {} items",
                    number_text(&schema["maxItems"])
                ),
            );
            return;
        }
        if let Some(min) = schema.get("minItems").and_then(Value::as_f64)
            && len < min
        {
            self.issue(
                path,
                "minItems",
                format!(
                    "must NOT have fewer than {} items",
                    number_text(&schema["minItems"])
                ),
            );
            return;
        }
        if schema.get("uniqueItems") == Some(&Value::Bool(true))
            && let Some(list) = data.as_array()
        {
            for i in (0..list.len()).rev() {
                for j in (0..i).rev() {
                    if list[i] == list[j] {
                        self.issue(
                            path,
                            "uniqueItems",
                            format!(
                                "must NOT have duplicate items (items ## {j} and {i} are identical)"
                            ),
                        );
                        return;
                    }
                }
            }
        }
        if let Some(items) = schema.get("items").filter(|i| i.is_object())
            && let Some(list) = data.as_array_mut()
        {
            for (i, item) in list.iter_mut().enumerate() {
                if !self.check(items, item, &format!("{path}/{i}"), composite) {
                    return;
                }
            }
        }
    }

    fn object(&mut self, schema: &Value, data: &mut Value, path: &str, composite: bool) {
        let props = schema.get("properties").and_then(Value::as_object);
        if !composite && let (Some(props), Some(obj)) = (props, data.as_object_mut()) {
            for (name, s) in props {
                if let Some(default) = s.get("default")
                    && !obj.contains_key(name)
                {
                    obj.insert(name.clone(), default.clone());
                }
            }
        }
        let obj = data.as_object().cloned().unwrap_or_default();
        let count = obj.len() as f64;
        if let Some(max) = schema.get("maxProperties").and_then(Value::as_f64)
            && count > max
        {
            self.issue(
                path,
                "maxProperties",
                format!(
                    "must NOT have more than {} properties",
                    number_text(&schema["maxProperties"])
                ),
            );
            return;
        }
        if let Some(min) = schema.get("minProperties").and_then(Value::as_f64)
            && count < min
        {
            self.issue(
                path,
                "minProperties",
                format!(
                    "must NOT have fewer than {} properties",
                    number_text(&schema["minProperties"])
                ),
            );
            return;
        }
        if let Some(Value::Array(required)) = schema.get("required") {
            for r in required.iter().filter_map(Value::as_str) {
                if !obj.contains_key(r) {
                    self.issues.push(Issue {
                        instance: path.to_string(),
                        path: format!("{path}/{r}"),
                        keyword: "required",
                        message: format!("must have required property '{r}'"),
                    });
                    return;
                }
            }
        }
        match schema.get("additionalProperties") {
            Some(Value::Bool(false)) => {
                for key in obj.keys() {
                    if !props.is_some_and(|p| p.contains_key(key)) {
                        self.issues.push(Issue {
                            instance: path.to_string(),
                            path: format!("{path}/{key}"),
                            keyword: "additionalProperties",
                            message: "must NOT have additional properties".into(),
                        });
                        return;
                    }
                }
            }
            Some(extra @ Value::Object(_)) => {
                let keys: Vec<String> = obj
                    .keys()
                    .filter(|k| !props.is_some_and(|p| p.contains_key(*k)))
                    .cloned()
                    .collect();
                for key in keys {
                    if let Some(v) = data.get_mut(&key)
                        && !self.check(extra, v, &format!("{path}/{key}"), composite)
                    {
                        return;
                    }
                }
            }
            _ => {}
        }
        if let Some(props) = props {
            for (name, s) in props {
                if let Some(v) = data.get_mut(name)
                    && !self.check(s, v, &format!("{path}/{name}"), composite)
                {
                    return;
                }
            }
        }
    }
}

fn format_ok(format: &str, s: &str) -> bool {
    static UUID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:urn:uuid:)?[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}$").unwrap()
    });
    static EMAIL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^[a-z0-9.!#$%&'*+/=?^_`{|}~-]+@[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)*$").unwrap()
    });
    static DATE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^\d\d\d\d-[0-1]\d-[0-3]\d$").unwrap());
    static DATE_TIME: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\d\d\d\d-[0-1]\d-[0-3]\d[t\s](?:[0-2]\d:[0-5]\d:[0-5]\d|23:59:60)(?:\.\d+)?(?:z|[+-]\d\d(?::?\d\d)?)$").unwrap()
    });
    match format {
        "uuid" => UUID.is_match(s),
        "email" => EMAIL.is_match(s),
        "date" => DATE.is_match(s),
        "date-time" => DATE_TIME.is_match(s),
        _ => true,
    }
}

/// Ajv's errorsText with dataVar "request"
pub fn issues_text(issues: &[Issue]) -> String {
    if issues.is_empty() {
        return "No errors".into();
    }
    issues
        .iter()
        .map(|i| format!("request{} {}", i.instance, i.message))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The schemas for a request's parameters, as the validator builds them
pub fn parameter_schemas(spec: &Spec, op: &Value) -> Map<String, Value> {
    let mut out = Map::new();
    for field in ["query", "headers", "params", "cookies"] {
        out.insert(field.into(), Value::Object(Map::new()));
    }
    for p in op["parameters"].as_array().into_iter().flatten() {
        let p = spec.resolve(p);
        let field = match p["in"].as_str() {
            Some("query") => "query",
            Some("header") => "headers",
            Some("path") => "params",
            Some("cookie") => "cookies",
            _ => continue,
        };
        let name = if field == "headers" {
            p["name"].as_str().unwrap_or("").to_lowercase()
        } else {
            p["name"].as_str().unwrap_or("").to_string()
        };
        let schema = spec.resolve(&p["schema"]).clone();
        let entry = out.get_mut(field).unwrap();
        if entry.get("properties").is_none() {
            *entry = serde_json::json!({ "type": "object", "properties": {} });
        }
        entry["properties"][&name] = schema;
        if p["required"] == Value::Bool(true) {
            match entry.get_mut("required") {
                Some(Value::Array(list)) => list.push(Value::String(name)),
                _ => entry["required"] = Value::Array(vec![Value::String(name)]),
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_routes_like_the_validator() {
        let spec = &*SPEC;
        let (r, p) = spec.find("/api/v1/movie/550").unwrap().unwrap();
        assert_eq!(r.template, "/movie/{movieId}");
        assert_eq!(p, vec![("movieId".to_string(), "550".to_string())]);
        let (r, _) = spec.find("/api/v1/Settings/About/").unwrap().unwrap();
        assert_eq!(r.template, "/settings/about");
        assert!(spec.find("/api/v1/nope").unwrap().is_none());
        assert!(spec.find("/api/v1/movie/%E0%A4%A").is_err());
        let (r, _) = spec
            .find("/api/v1/settings/plex/library/sync")
            .unwrap()
            .unwrap();
        assert_eq!(r.template, "/settings/plex/library/sync");
    }

    #[test]
    fn words_problems_like_ajv() {
        let spec = &*SPEC;
        let schema = json!({"oneOf": [
            {"type": "array", "items": {"type": "number", "minimum": 0}},
            {"type": "string", "enum": ["all"]}
        ]});
        let mut c = Checker::new(spec, false);
        assert!(!c.check(&schema, &mut json!(5), "/body/seasons", false));
        assert_eq!(
            issues_text(&c.issues),
            "request/body/seasons must be array, request/body/seasons must be string, request/body/seasons must be equal to one of the allowed values: all, request/body/seasons must match exactly one schema in oneOf"
        );
        let mut c = Checker::new(spec, true);
        let mut q = json!({"take": "abc"});
        let s = json!({"type": "object", "properties": {"take": {"type": "number"}, "page": {"type": "number", "default": 1}}});
        assert!(!c.check(&s, &mut q, "/query", false));
        assert_eq!(issues_text(&c.issues), "request/query/take must be number");
        let mut c = Checker::new(spec, true);
        let mut q = json!({"take": "5"});
        assert!(c.check(&s, &mut q, "/query", false));
        assert_eq!(q, json!({"take": 5, "page": 1}));
    }
}
