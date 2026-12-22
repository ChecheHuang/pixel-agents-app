//! 照 JavaScript 的規則看 JSON 值：真假值、`String(x)`／樣板字串、`JSON.stringify` 的物件 key 順序、數字比較時的轉型。
//!
//! 素材訊息要跟 Node 版逐位元組相同，而 manifest／版面是使用者給的 JSON，TS 端直接把裡面的值原樣轉送或拿來判斷
//! （`x ? … : …`、`a ?? b`、`` `${id}_…` ``）。這些地方用這組函式，行為才會跟 Node 一致，連奇怪的輸入也一樣。

use serde_json::{Map, Number, Value};

/// JS 的真假值：`undefined`（None）、`null`、`false`、`0`、`NaN`、`""` 是假，其餘（含空陣列、空物件）是真。
pub fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(_) | Value::Object(_)) => true,
    }
}

/// JS 的 `a ?? b`：`undefined` 與 `null` 才換成 b。
pub fn nullish_or<'a>(a: Option<&'a Value>, b: Option<&'a Value>) -> Option<&'a Value> {
    match a {
        None | Some(Value::Null) => b,
        Some(_) => a,
    }
}

/// JS 的 `String(x)`（也是樣板字串 `${x}` 的結果）。`None` 是 `undefined`。
pub fn to_js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_owned(),
        Some(Value::Null) => "null".to_owned(),
        Some(Value::Bool(b)) => b.to_string(),
        Some(Value::Number(n)) => number_to_js_string(n),
        Some(Value::String(s)) => s.clone(),
        // Array.prototype.toString：元素用逗號接起來，null／undefined 變空字串
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => to_js_string(Some(other)),
            })
            .collect::<Vec<_>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_owned(),
    }
}

/// JS 印數字的寫法（整數不帶小數點、極大值用 `1e+21`）。serde 的 f64 輸出在一般範圍跟 JS 相同（都是最短表示）。
pub fn number_to_js_string(n: &Number) -> String {
    if n.is_u64() || n.is_i64() {
        return n.to_string();
    }
    let Some(f) = n.as_f64() else { return n.to_string() };
    f64_to_js_string(f)
}

/// 超過這個絕對值 JS 改用指數寫法（Number.prototype.toString 的規格）。
const JS_EXPONENT_THRESHOLD: f64 = 1e21;
/// 小於這個絕對值（且不是 0）JS 也改用指數寫法。
const JS_SMALL_EXPONENT_THRESHOLD: f64 = 1e-6;

pub fn f64_to_js_string(f: f64) -> String {
    if f.is_nan() {
        return "NaN".to_owned();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity".to_owned() } else { "-Infinity".to_owned() };
    }
    if f == 0.0 {
        return "0".to_owned();
    }
    if f.abs() >= JS_EXPONENT_THRESHOLD || f.abs() < JS_SMALL_EXPONENT_THRESHOLD {
        // Rust 寫成 1e21／1e-7，JS 是 1e+21／1e-7
        let exp = format!("{f:e}");
        return match exp.split_once('e') {
            Some((mantissa, power)) if !power.starts_with('-') => format!("{mantissa}e+{power}"),
            _ => exp,
        };
    }
    format!("{f}")
}

/// 數字比較（`x < width`）時 JS 把 width 轉成的數字（ToNumber）。
pub fn to_js_number(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Null) => 0.0,
        Some(Value::Bool(b)) => f64::from(u8::from(*b)),
        Some(Value::Number(n)) => n.as_f64().unwrap_or(f64::NAN),
        Some(Value::String(s)) => string_to_js_number(s),
        Some(Value::Array(items)) => match items.as_slice() {
            [] => 0.0,
            [only] => to_js_number(Some(&Value::String(to_js_string(Some(only))))),
            _ => f64::NAN,
        },
        Some(Value::Object(_)) => f64::NAN,
    }
}

/// `Number("…")` 的常見情況：前後空白忽略、空字串是 0、十進位與 0x 十六進位；其他寫法當 NaN。
fn string_to_js_number(s: &str) -> f64 {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).map_or(f64::NAN, |v| v as f64);
    }
    match trimmed {
        "Infinity" | "+Infinity" => f64::INFINITY,
        "-Infinity" => f64::NEG_INFINITY,
        // Rust 的 parse 也收 "inf"／"nan"，JS 不收
        _ if trimmed.chars().any(|c| c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E')) => f64::NAN,
        _ => trimmed.parse::<f64>().unwrap_or(f64::NAN),
    }
}

/// `for (let i = 0; i < limit; i++)` 會跑幾次（limit 是 JS 數字）。
pub fn loop_count(limit: f64) -> u64 {
    if limit.is_nan() || limit <= 0.0 {
        return 0;
    }
    // f64 → u64 的 as 轉換會飽和，超大值不會溢位（呼叫端另外限制大小）
    limit.ceil() as u64
}

/// JS 物件「陣列索引」形式的 key 上限（2^32 − 2）。這種 key 不論加入順序，JSON.stringify 都排在最前面、由小到大。
const MAX_ARRAY_INDEX: u64 = 4_294_967_294;

/// key 是不是 JS 的陣列索引（`"0"`、`"42"`；不含 `"01"`、`"-1"`、`"1.5"`）。回傳它的數值。
pub fn array_index_key(key: &str) -> Option<u64> {
    let canonical = key == "0" || (!key.starts_with('0') && !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()));
    if !canonical {
        return None;
    }
    key.parse::<u64>().ok().filter(|n| *n <= MAX_ARRAY_INDEX)
}

/// 依 JS 物件的 key 順序排：陣列索引在前由小到大，其餘維持加入順序。
pub fn js_key_order<T>(entries: impl IntoIterator<Item = (String, T)>) -> Vec<(String, T)> {
    let (mut indexed, named): (Vec<_>, Vec<_>) = entries.into_iter().partition(|(k, _)| array_index_key(k).is_some());
    // sort_by_key 是穩定排序；索引 key 不會重複，所以順序完全由數值決定
    indexed.sort_by_key(|(k, _)| array_index_key(k));
    indexed.into_iter().chain(named).collect()
}

/// 小於這個絕對值的整數 f64 可以無損轉成 i64（2^53）。
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_992.0;

/// 把 JSON 值整理成「`JSON.parse` 後再 `JSON.stringify`」會得到的樣子：每個物件的 key 排成 JS 的順序，
/// 寫成 `16.0`、`-0.0` 的數字變成 `16`、`0`（JS 的數字沒有整數／小數之分；serde 會保留 `.0`）。
pub fn with_js_key_order(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let ordered = js_key_order(map.into_iter().map(|(k, v)| (k, with_js_key_order(v))));
            Value::Object(ordered.into_iter().collect::<Map<String, Value>>())
        }
        Value::Array(items) => Value::Array(items.into_iter().map(with_js_key_order).collect()),
        Value::Number(n) => Value::Number(integral_float_as_integer(n)),
        other => other,
    }
}

fn integral_float_as_integer(n: Number) -> Number {
    if n.is_u64() || n.is_i64() {
        return n;
    }
    match n.as_f64() {
        // 在安全整數範圍內，f64 → i64 是精確的
        Some(f) if f.fract() == 0.0 && f.abs() < MAX_SAFE_INTEGER => Number::from(f as i64),
        _ => n,
    }
}

/// 依 UTF-16 code unit 比較（JS 的 `Array.prototype.sort()` 預設比法）。跟 Rust 字串的位元組比較只在
/// BMP 以外的字元與 U+E000–U+FFFF 之間不同。
pub fn utf16_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.encode_utf16().cmp(b.encode_utf16())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn truthiness_follows_js() {
        let falsy = [json!(null), json!(false), json!(0), json!(0.0), json!("")];
        assert!(falsy.iter().all(|v| !truthy(Some(v))));
        assert!(!truthy(None));
        let truthy_values = [json!(true), json!(1), json!(-0.5), json!("0"), json!([]), json!({})];
        assert!(truthy_values.iter().all(|v| truthy(Some(v))));
    }

    #[test]
    fn nullish_skips_only_null_and_undefined() {
        let fallback = json!("b");
        assert_eq!(nullish_or(Some(&json!(null)), Some(&fallback)), Some(&fallback));
        assert_eq!(nullish_or(None, Some(&fallback)), Some(&fallback));
        assert_eq!(nullish_or(Some(&json!("")), Some(&fallback)), Some(&json!("")));
        assert_eq!(nullish_or(Some(&json!(0)), Some(&fallback)), Some(&json!(0)));
    }

    #[test]
    fn string_conversion_follows_js() {
        assert_eq!(to_js_string(None), "undefined");
        assert_eq!(to_js_string(Some(&json!(null))), "null");
        assert_eq!(to_js_string(Some(&json!(3))), "3");
        assert_eq!(to_js_string(Some(&json!(1.5))), "1.5");
        assert_eq!(to_js_string(Some(&json!(1e21))), "1e+21");
        assert_eq!(to_js_string(Some(&json!(1.0))), "1");
        assert_eq!(to_js_string(Some(&json!([1, null, "a"]))), "1,,a");
        assert_eq!(to_js_string(Some(&json!({"a": 1}))), "[object Object]");
    }

    #[test]
    fn number_coercion_follows_js() {
        assert_eq!(to_js_number(Some(&json!("16"))), 16.0);
        assert_eq!(to_js_number(Some(&json!(" 8 "))), 8.0);
        assert_eq!(to_js_number(Some(&json!(""))), 0.0);
        assert_eq!(to_js_number(Some(&json!(null))), 0.0);
        assert_eq!(to_js_number(Some(&json!(true))), 1.0);
        assert!(to_js_number(Some(&json!("inf"))).is_nan());
        assert!(to_js_number(Some(&json!("abc"))).is_nan());
        assert!(to_js_number(None).is_nan());
        assert_eq!(to_js_number(Some(&json!([4]))), 4.0);
        assert_eq!(loop_count(16.0), 16);
        assert_eq!(loop_count(2.5), 3);
        assert_eq!(loop_count(f64::NAN), 0);
        assert_eq!(loop_count(-3.0), 0);
    }

    #[test]
    fn object_keys_are_ordered_like_js() {
        let value: Value = serde_json::from_str(r#"{"b":1,"10":2,"2":3,"01":4,"a":{"z":1,"3":2}}"#).unwrap();
        let ordered = serde_json::to_string(&with_js_key_order(value)).unwrap();
        assert_eq!(ordered, r#"{"2":3,"10":2,"b":1,"01":4,"a":{"3":2,"z":1}}"#);
        assert_eq!(array_index_key("4294967294"), Some(4_294_967_294));
        assert_eq!(array_index_key("4294967295"), None);
        assert_eq!(array_index_key("-1"), None);
        let floats: Value = serde_json::from_str(r#"[16.0,-0.0,1.5,1e300]"#).unwrap();
        assert_eq!(serde_json::to_string(&with_js_key_order(floats)).unwrap(), "[16,0,1.5,1e+300]");
    }

    #[test]
    fn utf16_order_differs_from_byte_order_like_js() {
        // U+FF5E（BMP 後段）在 UTF-8 比 😀（U+1F600）小，但 UTF-16 的代理對 0xD83D 比 0xFF5E 小
        assert_eq!(utf16_cmp("😀", "～"), std::cmp::Ordering::Less);
        assert_eq!("😀".cmp("～"), std::cmp::Ordering::Greater);
        assert_eq!(utf16_cmp("Upper", "claudio"), std::cmp::Ordering::Less);
    }
}
