//! Argument parsing and small date/number helpers shared by tool handlers.

use crate::app::App;
use anyhow::{anyhow, Result};
use rusqlite::Connection;
use serde_json::Value;

pub fn with_conn<T>(app: &App, f: impl FnOnce(&Connection) -> Result<T>) -> Result<T> {
    let conn = app.db.lock().unwrap();
    f(&conn)
}

pub fn arg_str(args: &Value, key: &str) -> Result<String> {
    match args.get(key) {
        Some(Value::String(s)) if !s.trim().is_empty() => Ok(s.clone()),
        Some(Value::String(_)) => Err(anyhow!("argument '{key}' must not be empty")),
        Some(Value::Number(n)) => Ok(n.to_string()),
        Some(_) => Err(anyhow!("argument '{key}' must be a string")),
        None => Err(anyhow!("missing required argument: {key}")),
    }
}

pub fn arg_opt_str(args: &Value, key: &str) -> Result<Option<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s.trim().is_empty() => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.clone())),
        Some(Value::Number(n)) => Ok(Some(n.to_string())),
        Some(_) => Err(anyhow!("argument '{key}' must be a string or null")),
    }
}

pub fn arg_i64(args: &Value, key: &str, default: i64) -> Result<i64> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or_else(|| anyhow!("argument '{key}' must be an integer")),
        Some(Value::String(s)) => s
            .trim()
            .parse::<i64>()
            .map_err(|_| anyhow!("argument '{key}' must be an integer")),
        Some(_) => Err(anyhow!("argument '{key}' must be an integer")),
    }
}

pub fn arg_usize(args: &Value, key: &str, default: usize) -> Result<usize> {
    let n = arg_i64(args, key, default as i64)?;
    if n < 0 {
        return Err(anyhow!("argument '{key}' must be >= 0"));
    }
    Ok(n as usize)
}

pub fn arg_f64(args: &Value, key: &str, default: f64) -> Result<f64> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Number(n)) => n.as_f64().ok_or_else(|| anyhow!("argument '{key}' must be a number")),
        Some(Value::String(s)) => s
            .trim()
            .parse::<f64>()
            .map_err(|_| anyhow!("argument '{key}' must be a number")),
        Some(_) => Err(anyhow!("argument '{key}' must be a number")),
    }
}

pub fn arg_opt_f64(args: &Value, key: &str) -> Result<Option<f64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => Ok(Some(arg_f64(args, key, 0.0)?)),
    }
}

pub fn arg_bool(args: &Value, key: &str, default: bool) -> Result<bool> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(anyhow!("argument '{key}' must be a boolean")),
    }
}

pub fn arg_string_array(args: &Value, key: &str) -> Result<Vec<String>> {
    match args.get(key) {
        Some(Value::Array(arr)) => {
            let mut out = Vec::new();
            for item in arr {
                match item {
                    Value::String(s) if !s.trim().is_empty() => out.push(s.clone()),
                    _ => return Err(anyhow!("argument '{key}' must be an array of non-empty strings")),
                }
            }
            Ok(out)
        }
        Some(Value::String(s)) => Ok(vec![s.clone()]),
        Some(_) => Err(anyhow!("argument '{key}' must be an array of strings")),
        None => Err(anyhow!("missing required argument: {key}")),
    }
}

pub fn arg_string_array_opt(args: &Value, key: &str) -> Result<Vec<String>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(_) => arg_string_array(args, key),
    }
}

pub fn arg_fmt(args: &Value) -> Result<String> {
    let fmt = arg_opt_str(args, "response_format")?.unwrap_or_else(|| "detailed".to_string());
    match fmt.as_str() {
        "detailed" | "concise" => Ok(fmt),
        other => Err(anyhow!("invalid response_format '{other}': expected 'detailed' or 'concise'")),
    }
}

pub fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

pub fn round4(v: f64) -> f64 {
    (v * 10000.0).round() / 10000.0
}

pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m as i64) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

pub fn parse_date_days(s: &str) -> Option<i64> {
    let s = s.trim();
    let date = s.get(0..10)?;
    let mut parts = date.split('-');
    let y = parts.next()?.parse::<i64>().ok()?;
    let m = parts.next()?.parse::<u32>().ok()?;
    let d = parts.next()?.parse::<u32>().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(days_from_civil(y, m, d))
}

pub fn median(values: &mut [f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = values.len();
    if n % 2 == 1 {
        values[n / 2]
    } else {
        (values[n / 2 - 1] + values[n / 2]) / 2.0
    }
}
