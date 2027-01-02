//! The checks Seerr makes with zod 4 (z.coerce.number(), z.nativeEnum, ...) and
//! its answer when one fails: 500 with the list of problems as zod words them.

use serde_json::{Value, json};

use crate::error::ApiError;

/// JavaScript's Number(): what z.coerce.number() starts from
pub fn js_number(v: Option<&Value>) -> f64 {
    match v {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => *b as i64 as f64,
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => string_number(s),
        Some(Value::Array(a)) => match a.as_slice() {
            [] => 0.0,
            [one] => match one {
                Value::String(s) => string_number(s),
                Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
                Value::Null => 0.0,
                Value::Bool(b) => string_number(if *b { "true" } else { "false" }),
                _ => f64::NAN,
            },
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

fn string_number(s: &str) -> f64 {
    let t = s.trim();
    if t.is_empty() {
        return 0.0;
    }
    let radix = |prefix: &str, base: u32| {
        t.strip_prefix(prefix)
            .or_else(|| t.strip_prefix(&prefix.to_uppercase()))
            .map(|digits| {
                i64::from_str_radix(digits, base)
                    .map(|n| n as f64)
                    .unwrap_or(f64::NAN)
            })
    };
    if let Some(n) = radix("0x", 16)
        .or_else(|| radix("0o", 8))
        .or_else(|| radix("0b", 2))
    {
        return n;
    }
    match t {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        _ if t.chars().all(|c| c.is_ascii_digit() || "+-.eE".contains(c)) => {
            t.parse().unwrap_or(f64::NAN)
        }
        _ => f64::NAN,
    }
}

/// The problems found so far, in the order of the schema's fields
#[derive(Default)]
pub struct Check(Vec<Value>);

impl Check {
    /// z.coerce.number(): the number, or a problem when it is not one
    pub fn number(&mut self, body: &Value, key: &str) -> Option<f64> {
        let n = js_number(body.get(key));
        if n.is_nan() {
            self.0.push(json!({
                "expected": "number",
                "code": "invalid_type",
                "received": "NaN",
                "path": [key],
                "message": "Invalid input: expected number, received NaN",
            }));
            return None;
        }
        Some(n)
    }

    /// z.coerce.number().int(), with .positive() or .nonnegative() after it
    pub fn whole(
        &mut self,
        body: &Value,
        key: &str,
        default: i64,
        minimum: i64,
        inclusive: bool,
    ) -> Option<i64> {
        if body.get(key).is_none() {
            return Some(default);
        }
        let n = self.number(body, key)?;
        if n.fract() != 0.0 || !n.is_finite() {
            self.0.push(json!({
                "expected": "int",
                "format": "safeint",
                "code": "invalid_type",
                "path": [key],
                "message": "Invalid input: expected int, received number",
            }));
            return None;
        }
        let too_small = if inclusive {
            n < minimum as f64
        } else {
            n <= minimum as f64
        };
        if too_small {
            self.0.push(json!({
                "origin": "number",
                "code": "too_small",
                "minimum": minimum,
                "inclusive": inclusive,
                "path": [key],
                "message": format!(
                    "Too small: expected number to be {}{minimum}",
                    if inclusive { ">=" } else { ">" }
                ),
            }));
            return None;
        }
        Some(n as i64)
    }

    /// z.nativeEnum / z.enum: one of the values (optional ones may be left out)
    pub fn one_of(
        &mut self,
        body: &Value,
        key: &str,
        values: &[&str],
        optional: bool,
    ) -> Option<String> {
        match body.get(key) {
            None if optional => None,
            Some(Value::String(s)) if values.contains(&s.as_str()) => Some(s.clone()),
            _ => {
                let list: Vec<String> = values.iter().map(|v| format!("\"{v}\"")).collect();
                self.0.push(json!({
                    "code": "invalid_value",
                    "values": values,
                    "path": [key],
                    "message": format!("Invalid option: expected one of {}", list.join("|")),
                }));
                None
            }
        }
    }

    /// The answer when something failed: zod's message, JSON.stringify(issues, null, 2)
    pub fn finish(self) -> Result<(), ApiError> {
        if self.0.is_empty() {
            return Ok(());
        }
        let text = serde_json::to_string_pretty(&Value::Array(self.0)).unwrap_or_default();
        Err(ApiError::message(500, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_as_javascript_reads_them() {
        assert!(js_number(None).is_nan());
        assert_eq!(js_number(Some(&json!(null))), 0.0);
        assert_eq!(js_number(Some(&json!(" 12 "))), 12.0);
        assert_eq!(js_number(Some(&json!(""))), 0.0);
        assert_eq!(js_number(Some(&json!("0x10"))), 16.0);
        assert!(js_number(Some(&json!("abc"))).is_nan());
        assert!(js_number(Some(&json!({}))).is_nan());
    }

    #[test]
    fn problems_worded_as_zod_4() {
        let mut c = Check::default();
        let body = json!({ "mediaType": "book" });
        c.one_of(&body, "mediaType", &["movie", "tv"], false);
        c.number(&body, "user");
        let Err(crate::error::ApiError::Message(_, text)) = c.finish() else {
            panic!("a problem")
        };
        assert!(text.starts_with("[\n  {\n    \"code\": \"invalid_value\""));
        assert!(
            text.contains(
                "\"message\": \"Invalid option: expected one of \\\"movie\\\"|\\\"tv\\\"\""
            )
        );
        assert!(text.contains("\"message\": \"Invalid input: expected number, received NaN\""));
    }
}
