//! Reads a schema: refuses what is outside the dialect, finds where each `$ref` points and
//! makes the list of parts the check goes over.

use std::collections::{BTreeMap, HashMap};

use regex_lite::Regex;
use serde_json::{Map, Value};

use crate::rules::{Count, End, Part, Rule};
use crate::value::{Amount, Excess, Kind, measure, with_step};
use crate::{DIALECT, Limits, SchemaError};

/// The keywords that say something about the schema and nothing about the value.
const ANNOTATIONS: [&str; 8] =
    ["$comment", "title", "description", "default", "examples", "deprecated", "readOnly", "writeOnly"];

/// The keywords that decide whether a value fits.
const RULES: [&str; 38] = [
    "$schema",
    "$id",
    "$defs",
    "$ref",
    "type",
    "enum",
    "const",
    "multipleOf",
    "minimum",
    "exclusiveMinimum",
    "maximum",
    "exclusiveMaximum",
    "minLength",
    "maxLength",
    "pattern",
    "prefixItems",
    "items",
    "contains",
    "minContains",
    "maxContains",
    "minItems",
    "maxItems",
    "uniqueItems",
    "properties",
    "patternProperties",
    "additionalProperties",
    "propertyNames",
    "minProperties",
    "maxProperties",
    "required",
    "dependentRequired",
    "allOf",
    "anyOf",
    "oneOf",
    "not",
    "if",
    "then",
    "else",
];

/// Reads `schema` into its parts, the whole first.
pub(crate) fn read(schema: &Value, limits: &Limits) -> Result<Vec<Part>, SchemaError> {
    let mut left = limits.schema_size;
    measure(schema, limits.depth, &mut left).map_err(|excess| match excess {
        Excess::Depth => SchemaError::TooDeep { limit: limits.depth },
        Excess::Size => SchemaError::TooLarge { limit: limits.schema_size },
    })?;
    let mut reader = Reader::default();
    reader.part(schema, String::new(), "false")?;
    reader.point_refs()?;
    let mut parts = reader.parts;
    for part in &mut parts {
        part.weight += part.rules.iter().map(Rule::weight).sum::<usize>();
    }
    if let Some(part) = endless(&parts) {
        return Err(SchemaError::Wrong {
            path: parts[part].path.clone(),
            why: "it comes back to itself without going into the value, so the check would never end"
                .to_owned(),
        });
    }
    Ok(parts)
}

#[derive(Default)]
struct Reader {
    parts: Vec<Part>,
    /// The part at each path.
    places: HashMap<String, usize>,
    /// Each `$ref` to point: the part it is in, its place among the rules and where it goes.
    refs: Vec<(usize, usize, String)>,
}

fn wrong(path: &str, keyword: &str, why: impl Into<String>) -> SchemaError {
    SchemaError::Wrong { path: with_step(path, keyword), why: why.into() }
}

/// A whole number from 0 up, which may be written `2.0`.
fn count(fields: &Map<String, Value>, keyword: &str, path: &str) -> Result<Option<u64>, SchemaError> {
    let Some(value) = fields.get(keyword) else { return Ok(None) };
    let whole = match value {
        Value::Number(number) => match Amount::of(number) {
            Amount::Whole(whole) => u64::try_from(whole).ok(),
            Amount::Real(_) => None,
        },
        _ => None,
    };
    whole.map(Some).ok_or_else(|| wrong(path, keyword, "it must be a whole number from 0 up"))
}

fn amount(fields: &Map<String, Value>, keyword: &str, path: &str) -> Result<Option<Amount>, SchemaError> {
    match fields.get(keyword) {
        None => Ok(None),
        Some(Value::Number(number)) => Ok(Some(Amount::of(number))),
        Some(_) => Err(wrong(path, keyword, "it must be a number")),
    }
}

fn object<'a>(
    fields: &'a Map<String, Value>,
    keyword: &str,
    path: &str,
) -> Result<Option<&'a Map<String, Value>>, SchemaError> {
    match fields.get(keyword) {
        None => Ok(None),
        Some(Value::Object(object)) => Ok(Some(object)),
        Some(_) => Err(wrong(path, keyword, "it must be an object")),
    }
}

fn names(value: &Value, path: &str, keyword: &str) -> Result<Vec<String>, SchemaError> {
    let refused = || wrong(path, keyword, "it must be a list of names of fields");
    let items = value.as_array().ok_or_else(refused)?;
    items.iter().map(|item| item.as_str().map(str::to_owned).ok_or_else(refused)).collect()
}

fn pattern(text: &str, path: &str, keyword: &str) -> Result<Regex, SchemaError> {
    Regex::new(text)
        .map_err(|error| wrong(path, keyword, format!("the pattern {text} cannot be used: {error}")))
}

impl Reader {
    /// Reads the schema at `path`, which is under `keyword`, and gives its place in the list.
    fn part(&mut self, schema: &Value, path: String, keyword: &'static str) -> Result<usize, SchemaError> {
        let id = self.parts.len();
        self.places.insert(path.clone(), id);
        self.parts.push(Part { path: path.clone(), rules: Vec::new(), weight: 1 });
        let rules = match schema {
            Value::Bool(true) => Vec::new(),
            Value::Bool(false) => vec![Rule::Never(keyword)],
            Value::Object(fields) => self.rules(id, fields, &path)?,
            other => {
                return Err(SchemaError::Wrong {
                    path,
                    why: format!(
                        "a schema is an object, true or false, and this is of type {}",
                        Kind::of(other).name()
                    ),
                });
            }
        };
        self.parts[id].rules = rules;
        Ok(id)
    }

    /// The schema under `keyword`, when there is one.
    fn under(
        &mut self,
        fields: &Map<String, Value>,
        keyword: &'static str,
        path: &str,
    ) -> Result<Option<usize>, SchemaError> {
        match fields.get(keyword) {
            None => Ok(None),
            Some(schema) => self.part(schema, with_step(path, keyword), keyword).map(Some),
        }
    }

    /// The list of schemas under `keyword`, when there is one.
    fn list(
        &mut self,
        fields: &Map<String, Value>,
        keyword: &'static str,
        path: &str,
    ) -> Result<Option<Vec<usize>>, SchemaError> {
        let schemas = match fields.get(keyword) {
            None => return Ok(None),
            Some(Value::Array(schemas)) if !schemas.is_empty() => schemas,
            Some(_) => return Err(wrong(path, keyword, "it must be a list with at least one schema")),
        };
        let path = with_step(path, keyword);
        let parts: Result<Vec<usize>, SchemaError> = schemas
            .iter()
            .enumerate()
            .map(|(index, schema)| self.part(schema, with_step(&path, &index.to_string()), keyword))
            .collect();
        parts.map(Some)
    }

    /// The schemas by name under `keyword`.
    fn named(
        &mut self,
        fields: &Map<String, Value>,
        keyword: &'static str,
        path: &str,
    ) -> Result<BTreeMap<String, usize>, SchemaError> {
        let mut named = BTreeMap::new();
        if let Some(schemas) = object(fields, keyword, path)? {
            let path = with_step(path, keyword);
            for (name, schema) in schemas {
                named.insert(name.clone(), self.part(schema, with_step(&path, name), keyword)?);
            }
        }
        Ok(named)
    }

    /// What `fields`, the schema at `path`, asks of a value.
    fn rules(
        &mut self,
        id: usize,
        fields: &Map<String, Value>,
        path: &str,
    ) -> Result<Vec<Rule>, SchemaError> {
        for keyword in fields.keys() {
            if !RULES.contains(&keyword.as_str()) && !ANNOTATIONS.contains(&keyword.as_str()) {
                return Err(SchemaError::Unsupported { path: path.to_owned(), keyword: keyword.clone() });
            }
        }
        about_itself(fields, path)?;
        let mut rules = Vec::new();
        match fields.get("$ref") {
            None => {}
            Some(Value::String(target)) => {
                self.refs.push((id, rules.len(), target.clone()));
                // Pointed once every part has its place.
                rules.push(Rule::Ref(id));
            }
            Some(_) => return Err(wrong(path, "$ref", "it must be text")),
        }
        self.named(fields, "$defs", path)?;
        any_value(fields, path, &mut rules)?;
        numbers(fields, path, &mut rules)?;
        counts(fields, path, &mut rules)?;
        if let Some(value) = fields.get("pattern") {
            let text = value.as_str().ok_or_else(|| wrong(path, "pattern", "it must be text"))?;
            rules.push(Rule::Pattern(pattern(text, path, "pattern")?));
        }
        self.arrays(fields, path, &mut rules)?;
        self.objects(fields, path, &mut rules)?;
        self.combined(fields, path, &mut rules)?;
        Ok(rules)
    }

    fn arrays(
        &mut self,
        fields: &Map<String, Value>,
        path: &str,
        rules: &mut Vec<Rule>,
    ) -> Result<(), SchemaError> {
        let prefix = self.list(fields, "prefixItems", path)?.unwrap_or_default();
        if let Some(part) = self.under(fields, "items", path)? {
            rules.push(Rule::Items { from: prefix.len(), part });
        }
        if !prefix.is_empty() {
            rules.push(Rule::PrefixItems(prefix));
        }
        let (least, most) = (count(fields, "minContains", path)?, count(fields, "maxContains", path)?);
        if let Some(part) = self.under(fields, "contains", path)? {
            rules.push(Rule::Contains { part, least: least.unwrap_or(1), most });
        }
        match fields.get("uniqueItems") {
            None | Some(Value::Bool(false)) => {}
            Some(Value::Bool(true)) => rules.push(Rule::UniqueItems),
            Some(_) => return Err(wrong(path, "uniqueItems", "it must be true or false")),
        }
        Ok(())
    }

    fn objects(
        &mut self,
        fields: &Map<String, Value>,
        path: &str,
        rules: &mut Vec<Rule>,
    ) -> Result<(), SchemaError> {
        // Before the values, so that what is missing comes first.
        if let Some(value) = fields.get("required") {
            rules.push(Rule::Required(names(value, path, "required")?));
        }
        if let Some(needs) = object(fields, "dependentRequired", path)? {
            let inside = with_step(path, "dependentRequired");
            let needs: Result<Vec<(String, Vec<String>)>, SchemaError> =
                needs.iter().map(|(name, value)| Ok((name.clone(), names(value, &inside, name)?))).collect();
            rules.push(Rule::RequiredWith(needs?));
        }
        let named = self.named(fields, "properties", path)?;
        let mut patterns = Vec::new();
        for (text, part) in self.named(fields, "patternProperties", path)? {
            patterns.push((pattern(&text, path, "patternProperties")?, part));
        }
        let others = self.under(fields, "additionalProperties", path)?;
        if !named.is_empty() || !patterns.is_empty() || others.is_some() {
            rules.push(Rule::Fields { named, patterns, others });
        }
        if let Some(part) = self.under(fields, "propertyNames", path)? {
            rules.push(Rule::FieldNames(part));
        }
        Ok(())
    }

    fn combined(
        &mut self,
        fields: &Map<String, Value>,
        path: &str,
        rules: &mut Vec<Rule>,
    ) -> Result<(), SchemaError> {
        if let Some(parts) = self.list(fields, "allOf", path)? {
            rules.push(Rule::AllOf(parts));
        }
        if let Some(parts) = self.list(fields, "anyOf", path)? {
            rules.push(Rule::AnyOf(parts));
        }
        if let Some(parts) = self.list(fields, "oneOf", path)? {
            rules.push(Rule::OneOf(parts));
        }
        if let Some(part) = self.under(fields, "not", path)? {
            rules.push(Rule::Not(part));
        }
        let when = self.under(fields, "if", path)?;
        let then = self.under(fields, "then", path)?;
        let otherwise = self.under(fields, "else", path)?;
        // With no `if`, the other two ask nothing: the dialect says so.
        if let Some(when) = when {
            rules.push(Rule::If { when, then, otherwise });
        }
        Ok(())
    }

    /// Points each `$ref` to its part, now that all have their places.
    fn point_refs(&mut self) -> Result<(), SchemaError> {
        for (part, rule, target) in std::mem::take(&mut self.refs) {
            let found = match target.strip_prefix('#') {
                None => {
                    Err("only a reference inside the same schema is read, such as #/$defs/name".to_owned())
                }
                Some(pointer) => unescaped(pointer)
                    .and_then(|pointer| self.places.get(&pointer).copied())
                    .ok_or_else(|| format!("there is no schema at {target}")),
            };
            let found = found.map_err(|why| wrong(&self.parts[part].path, "$ref", why))?;
            self.parts[part].rules[rule] = Rule::Ref(found);
        }
        Ok(())
    }
}

/// The keywords about the schema as a whole, which only the outermost one has.
fn about_itself(fields: &Map<String, Value>, path: &str) -> Result<(), SchemaError> {
    for keyword in ["$schema", "$id"] {
        match fields.get(keyword) {
            None => {}
            Some(_) if !path.is_empty() => {
                return Err(wrong(path, keyword, "only the whole schema may have it"));
            }
            Some(Value::String(_)) => {}
            Some(_) => return Err(wrong(path, keyword, "it must be text")),
        }
    }
    match fields.get("$schema").and_then(Value::as_str) {
        Some(dialect) if dialect.trim_end_matches('#') != DIALECT => {
            Err(wrong(path, "$schema", format!("the dialect read here is {DIALECT}, not {dialect}")))
        }
        _ => Ok(()),
    }
}

/// `type`, `enum` and `const`.
fn any_value(fields: &Map<String, Value>, path: &str, rules: &mut Vec<Rule>) -> Result<(), SchemaError> {
    if let Some(value) = fields.get("type") {
        let refused = || {
            wrong(
                path,
                "type",
                "it must be null, boolean, integer, number, string, array or object, or a list of them",
            )
        };
        let kind = |value: &Value| value.as_str().and_then(Kind::named).ok_or_else(refused);
        let kinds = match value {
            Value::Array(kinds) if !kinds.is_empty() => {
                kinds.iter().map(kind).collect::<Result<Vec<Kind>, SchemaError>>()?
            }
            other => vec![kind(other)?],
        };
        rules.push(Rule::Type(kinds));
    }
    match fields.get("enum") {
        None => {}
        Some(Value::Array(values)) if !values.is_empty() => rules.push(Rule::Enum(values.clone())),
        Some(_) => return Err(wrong(path, "enum", "it must be a list with at least one value")),
    }
    if let Some(value) = fields.get("const") {
        rules.push(Rule::Const(value.clone()));
    }
    Ok(())
}

fn numbers(fields: &Map<String, Value>, path: &str, rules: &mut Vec<Rule>) -> Result<(), SchemaError> {
    if let Some(step) = amount(fields, "multipleOf", path)? {
        if step.compare(Amount::Whole(0)) != Some(std::cmp::Ordering::Greater) {
            return Err(wrong(path, "multipleOf", "it must be above 0"));
        }
        rules.push(Rule::MultipleOf(step));
    }
    for end in [End::Minimum, End::ExclusiveMinimum, End::Maximum, End::ExclusiveMaximum] {
        if let Some(limit) = amount(fields, end.keyword(), path)? {
            rules.push(Rule::Bound(end, limit));
        }
    }
    Ok(())
}

fn counts(fields: &Map<String, Value>, path: &str, rules: &mut Vec<Rule>) -> Result<(), SchemaError> {
    for (keyword, of, least) in [
        ("minLength", Kind::String, true),
        ("maxLength", Kind::String, false),
        ("minItems", Kind::Array, true),
        ("maxItems", Kind::Array, false),
        ("minProperties", Kind::Object, true),
        ("maxProperties", Kind::Object, false),
    ] {
        if let Some(limit) = count(fields, keyword, path)? {
            rules.push(Rule::Count(Count { keyword, of, least, limit }));
        }
    }
    Ok(())
}

/// The pointer of a reference, whose special characters may come as `%20`.
fn unescaped(pointer: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(pointer.len());
    let mut rest = pointer.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        if *first == b'%' {
            let code = std::str::from_utf8(after.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(code, 16).ok()?);
            rest = &after[2..];
        } else {
            bytes.push(*first);
            rest = after;
        }
    }
    String::from_utf8(bytes).ok()
}

/// A part that, through `$ref`, `allOf` and the like, applies itself to the same value.
fn endless(parts: &[Part]) -> Option<usize> {
    #[derive(Clone, Copy, PartialEq)]
    enum Seen {
        Not,
        OnTheWay,
        Done,
    }
    let next: Vec<Vec<usize>> =
        parts.iter().map(|part| part.rules.iter().flat_map(Rule::in_place).collect()).collect();
    let mut seen = vec![Seen::Not; parts.len()];
    for start in 0..parts.len() {
        if seen[start] != Seen::Not {
            continue;
        }
        seen[start] = Seen::OnTheWay;
        // The way from `start`, and how many of each part's next ones were followed.
        let mut way = vec![(start, 0_usize)];
        while let Some((part, followed)) = way.last_mut() {
            let Some(to) = next[*part].get(*followed).copied() else {
                seen[*part] = Seen::Done;
                way.pop();
                continue;
            };
            *followed += 1;
            match seen[to] {
                Seen::OnTheWay => return Some(to),
                Seen::Not => {
                    seen[to] = Seen::OnTheWay;
                    way.push((to, 0));
                }
                Seen::Done => {}
            }
        }
    }
    None
}
