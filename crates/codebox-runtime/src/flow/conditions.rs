//! A step's `when` and `matcher`, as TreeJev's `src/flow/conditions.ts` reads them: dotted paths into the
//! turn record and the hook payload, and JavaScript regular expressions.

use serde_json::Value;

use super::model::{FlowCondition, FlowWhen};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConditionScope {
    pub turn: Value,
    pub payload: Value,
}

pub fn js_regex(pattern: &str) -> Result<fancy_regex::Regex, String> {
    fancy_regex::Regex::new(pattern).map_err(|err| err.to_string())
}

fn parse_array_index(key: &str) -> Option<usize> {
    if key == "0" {
        return Some(0);
    }
    if key.is_empty() || key.starts_with('0') || !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse::<usize>().ok()
}

pub fn read_path(path: &str, scope: &ConditionScope) -> Option<Value> {
    let mut parts = path.split('.');
    let mut current = match parts.next()? {
        "turn" => &scope.turn,
        "payload" => &scope.payload,
        _ => return None,
    };
    let mut array_len: Option<usize> = None;
    for key in parts {
        if array_len.is_some() {
            return None;
        }
        match current {
            Value::Object(map) => current = map.get(key)?,
            Value::Array(items) => {
                if key == "length" {
                    array_len = Some(items.len());
                } else {
                    let idx = parse_array_index(key)?;
                    current = items.get(idx)?;
                }
            }
            _ => return None,
        }
    }
    Some(match array_len {
        Some(len) => Value::from(len),
        None => current.clone(),
    })
}

fn js_strict_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Number(x), Value::Number(y)) => match (x.as_f64(), y.as_f64()) {
            (Some(xf), Some(yf)) => xf == yf,
            _ => x == y,
        },
        (Value::String(x), Value::String(y)) => x == y,
        _ => false,
    }
}

fn holds(condition: &FlowCondition, scope: &ConditionScope) -> bool {
    let value = read_path(&condition.path, scope);
    if let Some(exists) = condition.exists {
        return value.as_ref().is_some_and(|v| !v.is_null()) == exists;
    }
    if let Some(ref equals) = condition.equals {
        return value.as_ref().is_some_and(|v| js_strict_eq(v, equals));
    }
    if let Some(ref allowed) = condition.in_ {
        return value
            .as_ref()
            .is_some_and(|v| allowed.iter().any(|item| js_strict_eq(v, item)));
    }
    if let Some(ref pattern) = condition.matches {
        return value
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|s| js_regex(pattern).is_ok_and(|re| re.is_match(s).unwrap_or(false)));
    }
    false
}

pub fn when_holds(when: Option<&FlowWhen>, scope: &ConditionScope) -> bool {
    let Some(when) = when else {
        return true;
    };
    let all = when.all.as_deref().unwrap_or(&[]);
    let any = when.any.as_deref().unwrap_or(&[]);
    if !all.iter().all(|condition| holds(condition, scope)) {
        return false;
    }
    any.is_empty() || any.iter().any(|condition| holds(condition, scope))
}

fn tool_aliases(tool: &str) -> &'static [&'static str] {
    match tool {
        "Bash" => &["run_command"],
        "run_command" => &["Bash"],
        "Write" => &["write_to_file"],
        "Edit" => &["replace_file_content"],
        "MultiEdit" => &["replace_file_content"],
        "write_to_file" => &["Write"],
        "replace_file_content" => &["Edit", "MultiEdit"],
        _ => &[],
    }
}

pub fn matcher_accepts(matcher: Option<&str>, tool_name: Option<&Value>) -> bool {
    let Some(matcher) = matcher else {
        return true;
    };
    let Some(Value::String(tool)) = tool_name else {
        return false;
    };
    let Ok(regex) = js_regex(&format!("^(?:{matcher})$")) else {
        return false;
    };
    if regex.is_match(tool).unwrap_or(false) {
        return true;
    }
    tool_aliases(tool)
        .iter()
        .any(|alias| regex.is_match(alias).unwrap_or(false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn array_paths_and_regex() {
        let scope = ConditionScope {
            turn: json!({"arr": [{"x": 42}, "hi"]}),
            payload: json!({}),
        };
        assert_eq!(read_path("turn.arr.0.x", &scope), Some(json!(42)));
        assert_eq!(read_path("turn.arr.1", &scope), Some(json!("hi")));
        assert_eq!(read_path("turn.arr.01", &scope), None);
        assert_eq!(read_path("turn.arr.2", &scope), None);
        assert_eq!(read_path("turn.arr.length", &scope), Some(json!(2)));
        assert_eq!(read_path("turn.arr.length.x", &scope), None);
        assert!(js_regex("^(?!\\s*Waiting:)").is_ok());
        assert!(js_regex("(").is_err());
        assert!(!matcher_accepts(Some("["), Some(&json!("Edit"))));
    }
}
