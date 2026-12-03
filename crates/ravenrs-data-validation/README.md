# ravenrs-data-validation

Checks JSON against a schema, and says where each thing is wrong.

JSON that comes from a service, a language model or another node of a flow may lack a field or have
text where a number goes. This crate reads a schema once and checks values against it: whoever goes
on does so with data of the shape it expects, and whoever does not gets the path of each problem.
There is no GUI, no network and no file: a schema comes as a `serde_json::Value`, and so does a value.

```rust
use ravenrs_data_validation::Schema;
use serde_json::json;

let schema = Schema::new(&json!({
    "type": "object",
    "required": ["customer", "total"],
    "properties": {
        "customer": {
            "type": "object",
            "required": ["name"],
            "properties": { "name": { "type": "string", "minLength": 1 } }
        },
        "total": { "type": "number", "minimum": 0 }
    }
}))?;

assert!(schema.accepts(&json!({ "customer": { "name": "Ana" }, "total": 120.5 })));

let violations = schema.validate(&json!({ "customer": {}, "total": "120" })).expect_err("wrong data");
let said: Vec<String> = violations.iter().map(|violation| violation.to_string()).collect();
assert_eq!(said, ["/customer/name: is required", "/total: must be number, not string"]);
assert_eq!(violations[0].schema_path, "/properties/customer/required");
# Ok::<(), ravenrs_data_validation::SchemaError>(())
```

## The dialect

It reads a part of **JSON Schema 2020-12** (`DIALECT`), and nothing outside that part passes in
silence: a schema with a keyword that is not below is refused with `SchemaError::Unsupported`, which
names the keyword and where it is. A rule left aside would let through what it was written to stop.

| About | Keywords |
|---|---|
| Any value | `type`, `enum`, `const` |
| Numbers | `multipleOf`, `minimum`, `exclusiveMinimum`, `maximum`, `exclusiveMaximum` |
| Text | `minLength`, `maxLength`, `pattern` |
| Arrays | `prefixItems`, `items`, `contains`, `minContains`, `maxContains`, `minItems`, `maxItems`, `uniqueItems` |
| Objects | `properties`, `patternProperties`, `additionalProperties`, `propertyNames`, `minProperties`, `maxProperties`, `required`, `dependentRequired` |
| Schemas together | `allOf`, `anyOf`, `oneOf`, `not`, `if`, `then`, `else` |
| Reuse | `$defs`, and `$ref` to a place in the same schema (`#`, `#/$defs/address`) |
| Notes, which ask nothing of a value | `title`, `description`, `default`, `examples`, `deprecated`, `readOnly`, `writeOnly`, `$comment` |

`$schema` and `$id` may be on the whole schema only, and `$schema` must be the dialect's.

Not in it: `format` (write a `pattern`), references to other files or addresses, `$anchor`,
`$dynamicRef`, `dependentSchemas`, `unevaluatedItems`, `unevaluatedProperties`, the `content…`
keywords, and the words of older drafts, such as `definitions`.

What to know about the ones that are:

- A number is what it is worth: `1.0` is an integer and equals `1`. A fraction is compared as a
  `f64`, and 19.99 is a multiple of 0.01.
- `minLength` and `maxLength` count characters (Unicode scalar values), not bytes.
- `pattern` uses the syntax of `regex-lite`, in time that grows with the text and never explodes. It
  matches anywhere in the text unless it has `^` and `$`. A pattern it does not know, such as one
  with look-around, is refused with the schema.
- When no alternative of `anyOf` or `oneOf` fits but the type of the value leaves only one, as in "an
  address or null", the violations are the ones inside that alternative.

## The violations

Each `Violation` has the path of the value and the path of the rule, both JSON Pointers, the keyword
and a message. A missing field has the path it would have. They come in the order of the rules, and
all of them up to a limit, not just the first.

## The limits

`Limits` hold the depth and the size of the schema and of the value, the work of one check and how many
violations it lists. `Schema::with_limits` changes them. A schema over them is refused
(`SchemaError::TooDeep`, `SchemaError::TooLarge`), and so is one whose `$ref` comes back to itself
without going into the value. A value over them, or a check that would take more work than allowed, is
one violation with the keyword `LIMITS`: never an approval.

## In a flow

With the feature `flows`, `with_validation(catalog)` adds the node `validate` to a catalog of
`ravenrs-flows`. Its parameter `schema` is a schema. The items that fit go on as they came, and the
others go to the error output with what is wrong under `error`. Raven Flows has it as **Validar**.

Without the feature, it depends only on `serde_json` and `regex-lite`.
