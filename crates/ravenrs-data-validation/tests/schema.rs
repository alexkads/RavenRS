//! The dialect, keyword by keyword: what each one accepts and refuses, where a violation is, and
//! what makes a schema be refused. The expectations come from JSON Schema 2020-12.
#![allow(clippy::expect_used, reason = "tests fail loudly")]

use ravenrs_data_validation::{DIALECT, LIMITS, Limits, Schema, SchemaError, Violation};
use serde_json::{Value, json};

fn violations(schema: &Value, value: &Value) -> Vec<Violation> {
    Schema::new(schema).expect("a schema").validate(value).err().unwrap_or_default()
}

/// The path and the keyword of each violation.
fn places(schema: &Value, value: &Value) -> Vec<(String, &'static str)> {
    violations(schema, value).into_iter().map(|violation| (violation.path, violation.keyword)).collect()
}

/// `schema` accepts each of `good` and refuses each of `bad`.
fn holds(schema: &Value, good: &[Value], bad: &[Value]) {
    let read = Schema::new(schema).expect("a schema");
    for value in good {
        assert_eq!(read.validate(value), Ok(()), "{schema} accepts {value}");
    }
    for value in bad {
        assert!(!read.accepts(value), "{schema} refuses {value}");
    }
}

fn order() -> Value {
    json!({
        "$schema": DIALECT,
        "title": "An order",
        "type": "object",
        "required": ["customer", "items"],
        "additionalProperties": false,
        "properties": {
            "customer": { "$ref": "#/$defs/person" },
            "items": {
                "type": "array",
                "minItems": 1,
                "items": {
                    "type": "object",
                    "required": ["name", "price"],
                    "properties": { "name": { "type": "string" }, "price": { "type": "number", "minimum": 0 } }
                }
            }
        },
        "$defs": {
            "person": {
                "type": "object",
                "required": ["name"],
                "properties": { "name": { "type": "string", "minLength": 1 } }
            }
        }
    })
}

#[test]
fn a_missing_field_fails_with_the_path_of_the_field() {
    let found = violations(&order(), &json!({ "customer": {}, "items": [{ "name": "Pen", "price": 2 }] }));
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, "/customer/name");
    assert_eq!(found[0].schema_path, "/$defs/person/required");
    assert_eq!(found[0].keyword, "required");
    assert_eq!(found[0].to_string(), "/customer/name: is required");
}

#[test]
fn a_value_that_fits_passes() {
    let good = json!({ "customer": { "name": "Ana" }, "items": [{ "name": "Pen", "price": 2.5 }] });
    assert_eq!(Schema::new(&order()).expect("a schema").validate(&good), Ok(()));
}

#[test]
fn every_violation_is_listed_with_its_path() {
    let value = json!({
        "customer": { "name": "" },
        "items": [{ "name": "Pen", "price": 1 }, { "name": 7, "price": -1 }],
        "coupon/code": true
    });
    let mut found = places(&order(), &value);
    found.sort();
    let wanted = [
        ("/coupon~1code", "additionalProperties"),
        ("/customer/name", "minLength"),
        ("/items/1/name", "type"),
        ("/items/1/price", "minimum"),
    ];
    assert_eq!(found, wanted.map(|(path, keyword)| (path.to_owned(), keyword)));
    assert_eq!(places(&order(), &json!([])), [(String::new(), "type")], "the whole has the empty path");
}

#[test]
fn types_enums_and_constants() {
    holds(
        &json!({ "type": "integer" }),
        &[json!(1), json!(1.0), json!(-3)],
        &[json!(1.5), json!("1"), json!(null)],
    );
    holds(&json!({ "type": "number" }), &[json!(1), json!(1.5)], &[json!("1"), json!(true)]);
    holds(&json!({ "type": ["string", "null"] }), &[json!("a"), json!(null)], &[json!(0), json!([])]);
    holds(&json!({ "type": "object" }), &[json!({})], &[json!([]), json!(null)]);
    holds(
        &json!({ "enum": ["a", 1, null] }),
        &[json!("a"), json!(1.0), json!(null)],
        &[json!("b"), json!(false)],
    );
    holds(
        &json!({ "const": { "a": [1, 2], "b": 0 } }),
        &[json!({ "b": 0.0, "a": [1, 2] })],
        &[json!({ "a": [2, 1], "b": 0 }), json!({ "a": [1, 2] })],
    );
    holds(&json!(true), &[json!(null), json!({})], &[]);
    holds(&json!(false), &[], &[json!(null), json!({})]);
}

#[test]
fn numbers() {
    holds(
        &json!({ "minimum": 1, "maximum": 3 }),
        &[json!(1), json!(3), json!("9")],
        &[json!(0.9), json!(3.1)],
    );
    holds(
        &json!({ "exclusiveMinimum": 1, "exclusiveMaximum": 3 }),
        &[json!(1.1), json!(2)],
        &[json!(1), json!(3)],
    );
    holds(&json!({ "multipleOf": 5 }), &[json!(0), json!(-10), json!(15.0)], &[json!(7), json!(7.5)]);
    holds(&json!({ "multipleOf": 0.01 }), &[json!(19.99), json!(5)], &[json!(19.995)]);
    let large = u64::MAX;
    holds(&json!({ "maximum": large - 1 }), &[json!(large - 1)], &[json!(large)]);
}

#[test]
fn text() {
    holds(
        &json!({ "minLength": 2, "maxLength": 3 }),
        &[json!("ab"), json!("çãé"), json!(1)],
        &[json!("a"), json!("abcd")],
    );
    holds(&json!({ "pattern": "^[A-Z]{3}$" }), &[json!("ABC"), json!(3)], &[json!("ABCD"), json!("abc")]);
    holds(&json!({ "pattern": "b+" }), &[json!("abba")], &[json!("aa")]);
}

#[test]
fn arrays() {
    let pair = json!({ "prefixItems": [{ "type": "string" }, { "type": "number" }], "items": false });
    holds(&pair, &[json!(["a", 1]), json!(["a"]), json!([]), json!("a")], &[json!([1]), json!(["a", 1, 2])]);
    assert_eq!(places(&pair, &json!(["a", 1, 2])), [("/2".to_owned(), "items")]);
    holds(
        &json!({ "minItems": 1, "maxItems": 2 }),
        &[json!([1]), json!([1, 2])],
        &[json!([]), json!([1, 2, 3])],
    );
    holds(
        &json!({ "uniqueItems": true }),
        &[json!([1, 2, "1"]), json!([{ "a": 1 }, { "a": 2 }])],
        &[json!([1, 1.0]), json!([{ "a": 1, "b": 2 }, { "b": 2, "a": 1 }])],
    );
    assert_eq!(
        places(&json!({ "uniqueItems": true }), &json!([5, 6, 5])),
        [("/2".to_owned(), "uniqueItems")]
    );
    let number = json!({ "type": "number" });
    holds(&json!({ "contains": number }), &[json!(["a", 1])], &[json!([]), json!(["a"])]);
    holds(
        &json!({ "contains": number, "minContains": 2, "maxContains": 3 }),
        &[json!([1, 2]), json!(["a", 1, 2, 3])],
        &[json!([1]), json!([1, 2, 3, 4])],
    );
    holds(&json!({ "contains": number, "minContains": 0 }), &[json!([]), json!(["a"])], &[]);
}

#[test]
fn objects() {
    let codes = json!({
        "properties": { "name": { "type": "string" } },
        "patternProperties": { "^n_": { "type": "number" } },
        "additionalProperties": { "type": "boolean" }
    });
    holds(
        &codes,
        &[json!({ "name": "a", "n_1": 2, "other": true }), json!({})],
        &[json!({ "name": 1 }), json!({ "n_1": "2" }), json!({ "other": 1 })],
    );
    holds(
        &json!({ "minProperties": 1, "maxProperties": 2 }),
        &[json!({ "a": 1 })],
        &[json!({}), json!({ "a": 1, "b": 2, "c": 3 })],
    );
    let short = json!({ "propertyNames": { "maxLength": 3 } });
    holds(&short, &[json!({ "abc": 1 })], &[json!({ "abcd": 1 })]);
    assert_eq!(places(&short, &json!({ "abcd": 1 })), [("/abcd".to_owned(), "maxLength")]);
    let card = json!({ "dependentRequired": { "card": ["holder", "expiry"] } });
    holds(&card, &[json!({}), json!({ "card": 1, "holder": "a", "expiry": "b" })], &[json!({ "card": 1 })]);
    assert_eq!(
        places(&card, &json!({ "card": 1, "holder": "a" })),
        [("/expiry".to_owned(), "dependentRequired")]
    );
}

#[test]
fn schemas_together() {
    holds(&json!({ "allOf": [{ "minimum": 1 }, { "maximum": 3 }] }), &[json!(2)], &[json!(0), json!(4)]);
    holds(
        &json!({ "anyOf": [{ "type": "string" }, { "minimum": 5 }] }),
        &[json!("a"), json!(6)],
        &[json!(4)],
    );
    holds(
        &json!({ "oneOf": [{ "multipleOf": 3 }, { "multipleOf": 5 }] }),
        &[json!(3), json!(5)],
        &[json!(15), json!(4)],
    );
    holds(&json!({ "not": { "type": "null" } }), &[json!(0)], &[json!(null)]);
    let address = json!({
        "if": { "properties": { "country": { "const": "BR" } }, "required": ["country"] },
        "then": { "required": ["cep"] },
        "else": { "required": ["postcode"] }
    });
    holds(
        &address,
        &[json!({ "country": "BR", "cep": "1" }), json!({ "country": "PT", "postcode": "1" })],
        &[json!({ "country": "BR", "postcode": "1" }), json!({ "cep": "1" })],
    );
    holds(&json!({ "then": false }), &[json!(1)], &[]);
}

#[test]
fn an_alternative_that_is_the_only_one_of_the_type_says_what_is_wrong_inside_it() {
    let schema = json!({
        "anyOf": [{ "$ref": "#/$defs/address" }, { "type": "null" }],
        "$defs": { "address": { "type": "object", "required": ["street"] } }
    });
    assert_eq!(places(&schema, &json!({})), [("/street".to_owned(), "required")]);
    assert_eq!(places(&schema, &json!(3)), [(String::new(), "anyOf")], "a number is of neither");
    assert!(places(&schema, &json!(null)).is_empty());
}

#[test]
fn a_schema_that_uses_itself_checks_a_tree() {
    let tree = json!({
        "type": "object",
        "required": ["name"],
        "properties": { "name": { "type": "string" }, "children": { "type": "array", "items": { "$ref": "#" } } }
    });
    let value = json!({ "name": "a", "children": [{ "name": "b", "children": [{ "children": [] }] }] });
    assert_eq!(places(&tree, &value), [("/children/0/children/0/name".to_owned(), "required")]);
}

#[test]
fn a_reference_follows_the_escapes_of_a_pointer() {
    let schema = json!({
        "properties": { "a": { "$ref": "#/$defs/odd~1name%20here" } },
        "$defs": { "odd/name here": { "type": "string" } }
    });
    holds(&schema, &[json!({ "a": "x" })], &[json!({ "a": 1 })]);
}

#[test]
fn a_keyword_outside_the_dialect_is_refused_wherever_it_is() {
    for keyword in
        ["format", "unevaluatedProperties", "dependentSchemas", "definitions", "$anchor", "requred"]
    {
        let schema = json!({ "properties": { "a": { "type": "string", keyword: "x" } } });
        assert_eq!(
            Schema::new(&schema).err(),
            Some(SchemaError::Unsupported { path: "/properties/a".to_owned(), keyword: keyword.to_owned() })
        );
    }
    let error = Schema::new(&json!({ "format": "date" })).expect_err("format is not read");
    assert!(error.to_string().contains("format"), "{error}");
    // Also where no value would reach it.
    assert!(Schema::new(&json!({ "$defs": { "unused": { "format": "date" } } })).is_err());
    // A field may have any name: only the keywords of a schema are looked at.
    assert!(Schema::new(&json!({ "properties": { "format": { "type": "string" } } })).is_ok());
}

#[test]
fn a_schema_that_says_something_wrong_is_refused_with_where() {
    let refused = [
        (json!({ "type": "text" }), "/type"),
        (json!({ "type": [] }), "/type"),
        (json!({ "minLength": -1 }), "/minLength"),
        (json!({ "minLength": 1.5 }), "/minLength"),
        (json!({ "multipleOf": 0 }), "/multipleOf"),
        (json!({ "maximum": "3" }), "/maximum"),
        (json!({ "required": "name" }), "/required"),
        (json!({ "required": [1] }), "/required"),
        (json!({ "enum": [] }), "/enum"),
        (json!({ "anyOf": [] }), "/anyOf"),
        (json!({ "uniqueItems": 1 }), "/uniqueItems"),
        (json!({ "items": [{ "type": "string" }] }), "/items"),
        (json!({ "properties": { "a": 1 } }), "/properties/a"),
        (json!({ "properties": { "a": { "pattern": "(" } } }), "/properties/a/pattern"),
        (json!({ "$ref": "#/$defs/nobody" }), "/$ref"),
        (json!({ "$ref": "https://example.com/other.json" }), "/$ref"),
        (json!({ "$schema": "http://json-schema.org/draft-07/schema#" }), "/$schema"),
        (json!("string"), ""),
    ];
    for (schema, wanted) in refused {
        match Schema::new(&schema) {
            Err(SchemaError::Wrong { path, .. }) => assert_eq!(path, wanted, "{schema}"),
            other => panic!("{schema} gave {other:?}"),
        }
    }
}

#[test]
fn a_reference_that_goes_round_without_going_into_the_value_is_refused() {
    for schema in [
        json!({ "$ref": "#" }),
        json!({ "anyOf": [{ "type": "null" }, { "$ref": "#" }] }),
        json!({ "$ref": "#/$defs/a", "$defs": { "a": { "not": { "$ref": "#/$defs/b" } }, "b": { "$ref": "#/$defs/a" } } }),
    ] {
        assert!(matches!(Schema::new(&schema), Err(SchemaError::Wrong { .. })), "{schema}");
    }
}

/// `levels` arrays one inside the other.
fn nested(levels: usize) -> Value {
    (0..levels).fold(json!(1), |inner, _| json!([inner]))
}

#[test]
fn a_schema_over_the_limit_of_depth_is_refused() {
    // Each level of `not` is one object inside another.
    let deep =
        |levels: usize| (1..levels).fold(json!({ "type": "null" }), |inner, _| json!({ "not": inner }));
    let limits = Limits { depth: 8, ..Limits::default() };
    assert!(Schema::with_limits(&deep(8), limits).is_ok());
    assert_eq!(Schema::with_limits(&deep(9), limits).err(), Some(SchemaError::TooDeep { limit: 8 }));
    assert_eq!(Schema::new(&deep(65)).err(), Some(SchemaError::TooDeep { limit: 64 }));
    let small = Limits { schema_size: 20, ..Limits::default() };
    let long = json!({ "description": "more than twenty letters" });
    assert_eq!(Schema::with_limits(&long, small).err(), Some(SchemaError::TooLarge { limit: 20 }));
}

#[test]
fn a_value_over_the_limits_is_never_approved() {
    let only_limits = |schema: &Schema, value: &Value| {
        let found = schema.validate(value).expect_err("over the limits");
        assert_eq!(found.iter().map(|violation| violation.keyword).collect::<Vec<_>>(), [LIMITS]);
    };
    let limits = Limits { depth: 4, value_size: 100, ..Limits::default() };
    let anything = Schema::with_limits(&json!(true), limits).expect("a schema");
    assert!(anything.accepts(&nested(4)));
    only_limits(&anything, &nested(5));
    only_limits(&anything, &json!("x".repeat(200)));

    // Each `$defs` asks for the next one twice: thirty of them are a billion checks.
    let mut defs = serde_json::Map::new();
    for level in 0..30 {
        let next = json!({ "$ref": format!("#/$defs/d{}", level + 1) });
        defs.insert(format!("d{level}"), json!({ "allOf": [next, next] }));
    }
    defs.insert("d30".to_owned(), json!({ "type": "number" }));
    for schema in [
        json!({ "$ref": "#/$defs/d0", "$defs": defs }),
        // A check that stopped is no reason for `not` to say yes.
        json!({ "not": { "$ref": "#/$defs/d0" }, "$defs": defs }),
    ] {
        let limits = Limits { checks: 100_000, ..Limits::default() };
        only_limits(&Schema::with_limits(&schema, limits).expect("a small schema"), &json!(1));
    }
}

#[test]
fn it_lists_only_so_many_violations() {
    let limits = Limits { violations: 3, ..Limits::default() };
    let numbers = Schema::with_limits(&json!({ "items": { "type": "number" } }), limits).expect("a schema");
    let found = numbers.validate(&json!(["a", "b", "c", "d", "e"])).expect_err("none is a number");
    assert_eq!(found.iter().map(|violation| violation.path.as_str()).collect::<Vec<_>>(), ["/0", "/1", "/2"]);
}
