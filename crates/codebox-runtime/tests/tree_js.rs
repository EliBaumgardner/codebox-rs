//! Expected values recorded from Node on 2026-12-07 (`x.toFixed`, `String(x)`, `split(/\s+/)`,
//! `JSON.stringify`), which TreeJev's results are written with.

use codebox_runtime::trees::State;
use codebox_runtime::trees::js::{
    interpolate, number_to_string, split_whitespace, string_of, stringify_state, to_fixed,
    utf16_len,
};
use serde_json::{Value, json};

#[test]
fn to_fixed_rounds_the_exact_value_half_up() {
    let cases: &[(f64, &str, &str, &str)] = &[
        (0.125, "0.13", "13", "0.125"),
        (0.345, "0.34", "35", "0.345"),
        (1.005, "1.00", "100", "1.005"),
        (0.575, "0.57", "57", "0.575"),
        (0.3875, "0.39", "39", "0.388"),
        (0.65, "0.65", "65", "0.650"),
        (0.2, "0.20", "20", "0.200"),
        (0.6499999999999999, "0.65", "65", "0.650"),
        (2.5, "2.50", "250", "2.500"),
    ];
    for (x, two, percent, three) in cases {
        assert_eq!(to_fixed(*x, 2), *two, "{x}.toFixed(2)");
        assert_eq!(to_fixed(x * 100.0, 0), *percent, "({x}*100).toFixed(0)");
        assert_eq!(to_fixed(*x, 3), *three, "{x}.toFixed(3)");
    }
}

#[test]
fn numbers_print_as_javascript_prints_them() {
    let cases: &[(f64, &str)] = &[
        (0.5, "0.5"),
        (1.0, "1"),
        (0.35, "0.35"),
        (0.1 + 0.2, "0.30000000000000004"),
        (2.0, "2"),
        (0.7, "0.7"),
        (1e-7, "1e-7"),
        (123456789012.0, "123456789012"),
    ];
    for (x, text) in cases {
        assert_eq!(number_to_string(*x), *text);
    }
}

#[test]
fn split_keeps_the_empty_ends_javascript_keeps() {
    assert_eq!(split_whitespace(" a  b "), vec!["", "a", "b", ""]);
    assert_eq!(split_whitespace("a\tb\nc"), vec!["a", "b", "c"]);
    assert_eq!(split_whitespace(""), vec![""]);
    assert_eq!(split_whitespace("  "), vec!["", ""]);
}

#[test]
fn string_of_matches_javascript_string() {
    assert_eq!(string_of(Some(&json!(true))), "true");
    assert_eq!(string_of(Some(&json!(false))), "false");
    assert_eq!(string_of(Some(&json!(2))), "2");
    assert_eq!(string_of(Some(&json!(1.5))), "1.5");
    assert_eq!(string_of(Some(&Value::Null)), "");
    assert_eq!(string_of(None), "");
    assert_eq!(string_of(Some(&json!({}))), "[object Object]");
    assert_eq!(string_of(Some(&json!([1, 2]))), "1,2");
    assert_eq!(string_of(Some(&json!("text"))), "text");
}

#[test]
fn stringify_keeps_insertion_order_and_escapes_as_javascript() {
    let state: State = serde_json::from_str(
        r#"{"b":1,"a":"x\"y\n\u0001é","c":[1,{"y":true,"z":2}],"d":null,"e":1.5}"#,
    )
    .unwrap();
    assert_eq!(
        stringify_state(&state),
        "{\"b\":1,\"a\":\"x\\\"y\\n\\u0001é\",\"c\":[1,{\"y\":true,\"z\":2}],\"d\":null,\"e\":1.5}"
    );
}

#[test]
fn utf16_length_counts_code_units() {
    assert_eq!(utf16_len("abcd"), 4);
    assert_eq!(utf16_len("é"), 1);
    assert_eq!(utf16_len("𝄞"), 2);
}

#[test]
fn interpolate_fills_known_keys_and_leaves_the_rest() {
    let state: State = serde_json::from_str(
        r#"{"name":"Ada","n":2,"flag":true,"obj":{"a":1},"none":null,"dotted.key":"d"}"#,
    )
    .unwrap();
    assert_eq!(
        interpolate("Hi {{ name }} and ${n}", &state),
        "Hi Ada and 2"
    );
    assert_eq!(
        interpolate("{{flag}} {{obj}} {{none}} {{missing}} ${missing}", &state),
        "true {\"a\":1} {{none}} {{missing}} ${missing}"
    );
    assert_eq!(interpolate("{{dotted.key}}", &state), "d");
    assert_eq!(interpolate("", &state), "");
}

#[test]
fn nested_objects_keep_their_key_order() {
    let state: State =
        serde_json::from_str(r#"{"outer":{"zeta":1,"alpha":{"y":2,"b":3}}}"#).unwrap();
    assert_eq!(
        stringify_state(&state),
        r#"{"outer":{"zeta":1,"alpha":{"y":2,"b":3}}}"#
    );
}
