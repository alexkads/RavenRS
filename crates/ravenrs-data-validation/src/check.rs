//! Checks a value against the parts of a schema, noting where each violation is.

use std::cmp::Ordering;
use std::collections::HashSet;

use regex_lite::Regex;
use serde_json::{Map, Value};

use crate::rules::{Count, End, Part, Rule};
use crate::value::{Amount, Excess, Kind, measure, push_step, same, with_step, write_key};
use crate::{LIMITS, Limits, Violation};

/// How many schemas may be at work inside one another for each level of depth of a value: a
/// `$ref` to an `anyOf` of `$ref`s is three.
const SCHEMAS_PER_LEVEL: usize = 4;
/// How many values an `enum` violation lists, and how many letters of each.
const LISTED: usize = 5;
const LISTED_LETTERS: usize = 40;

/// Checks `value` against `parts`, the whole schema first.
pub(crate) fn check(parts: &[Part], limits: &Limits, value: &Value) -> Result<(), Vec<Violation>> {
    let stopped = |why: String| {
        Err(vec![Violation {
            path: String::new(),
            schema_path: String::new(),
            keyword: LIMITS,
            message: why,
        }])
    };
    let mut left = limits.value_size;
    match measure(value, limits.depth, &mut left) {
        Ok(()) => {}
        Err(Excess::Depth) => {
            return stopped(format!("it has more than {} levels one inside the other", limits.depth));
        }
        Err(Excess::Size) => return stopped(format!("its size is over the limit of {}", limits.value_size)),
    }
    let mut run = Run {
        parts,
        path: String::new(),
        found: Vec::new(),
        most: limits.violations.max(1),
        asking: false,
        checks: limits.checks,
        inside: limits.depth.max(1).saturating_mul(SCHEMAS_PER_LEVEL),
        stopped: None,
    };
    let fits = run.part(0, value);
    match run.stopped {
        Some(why) => stopped(why.to_owned()),
        None if fits => Ok(()),
        None => Err(run.found),
    }
}

struct Run<'a> {
    parts: &'a [Part],
    /// Where it is in the value.
    path: String,
    found: Vec<Violation>,
    /// How many violations it lists.
    most: usize,
    /// It only wants to know whether a value fits, as for an alternative: nothing is noted.
    asking: bool,
    /// How many checks it may still do.
    checks: usize,
    /// How many more schemas may go to work inside this one.
    inside: usize,
    /// Why it stopped before the end. Whatever it answered by then does not count.
    stopped: Option<&'static str>,
}

impl Run<'_> {
    /// Takes `work` from the checks it may do; false when there are not enough left.
    fn spend(&mut self, work: usize) -> bool {
        match self.checks.checked_sub(work) {
            Some(left) => self.checks = left,
            None => self.stopped = Some("checking it takes more work than the limit allows"),
        }
        self.stopped.is_none()
    }

    /// Whether `value` fits the part `id`.
    fn part(&mut self, id: usize, value: &Value) -> bool {
        let parts = self.parts;
        let part = &parts[id];
        if self.inside == 0 {
            self.stopped = Some("the schema applies too many schemas one inside the other to it");
        }
        if self.stopped.is_some() || !self.spend(part.weight) {
            return false;
        }
        self.inside -= 1;
        let mut fits = true;
        for rule in &part.rules {
            fits &= self.rule(part, rule, value);
            // Nothing more to learn.
            if !fits && (self.asking || self.found.len() >= self.most) {
                break;
            }
        }
        self.inside += 1;
        fits
    }

    /// Whether `value` fits the part `id`, noting nothing.
    fn would_fit(&mut self, id: usize, value: &Value) -> bool {
        let before = std::mem::replace(&mut self.asking, true);
        let fits = self.part(id, value);
        self.asking = before;
        fits
    }

    /// Checks `value`, which is at `step` of the one being checked.
    fn inner(&mut self, step: &str, id: usize, value: &Value) -> bool {
        let before = self.path.len();
        push_step(&mut self.path, step);
        let fits = self.part(id, value);
        self.path.truncate(before);
        fits
    }

    /// Notes that the value being checked violates `keyword` of `part`.
    fn fail(&mut self, part: &Part, keyword: &'static str, message: impl FnOnce() -> String) -> bool {
        if !self.asking && self.found.len() < self.most {
            // The keyword of the schema `false` is the one it is under, so its path has it.
            let never = part.rules.iter().any(|rule| matches!(rule, Rule::Never(_)));
            let schema_path = if never { part.path.clone() } else { with_step(&part.path, keyword) };
            self.found.push(Violation { path: self.path.clone(), schema_path, keyword, message: message() });
        }
        false
    }

    /// The same, about the field `name` of the value being checked.
    fn fail_at(
        &mut self,
        name: &str,
        part: &Part,
        keyword: &'static str,
        message: impl FnOnce() -> String,
    ) -> bool {
        let before = self.path.len();
        push_step(&mut self.path, name);
        self.fail(part, keyword, message);
        self.path.truncate(before);
        false
    }

    fn rule(&mut self, part: &Part, rule: &Rule, value: &Value) -> bool {
        match (rule, value) {
            (&Rule::Never(keyword), _) => self.fail(part, keyword, || "is not allowed".to_owned()),
            (Rule::Type(kinds), _) => {
                let found = Kind::of(value);
                kinds.iter().any(|kind| kind.takes(found))
                    || self.fail(part, "type", || {
                        format!("must be {}, not {}", kinds_named(kinds), found.name())
                    })
            }
            (Rule::Enum(values), _) => {
                values.iter().any(|allowed| same(allowed, value))
                    || self.fail(part, "enum", || format!("must be one of {}", listed(values)))
            }
            (Rule::Const(only), _) => {
                same(only, value) || self.fail(part, "const", || format!("must be {}", shortened(only)))
            }
            (Rule::MultipleOf(step), Value::Number(number)) => {
                Amount::of(number).is_multiple_of(*step)
                    || self.fail(part, "multipleOf", || format!("must be a multiple of {}", written(*step)))
            }
            (Rule::Bound(end, limit), Value::Number(number)) => {
                within(*end, Amount::of(number), *limit)
                    || self.fail(part, end.keyword(), || format!("must be {}", bound(*end, *limit)))
            }
            (Rule::Count(count), _) => self.count(part, *count, value),
            (Rule::Pattern(pattern), Value::String(text)) => {
                pattern.is_match(text)
                    || self.fail(part, "pattern", || format!("must match the pattern {}", pattern.as_str()))
            }
            (Rule::PrefixItems(parts), Value::Array(items)) => self.each(
                parts.iter().copied().zip(items).enumerate().map(|(index, (id, item))| (index, id, item)),
            ),
            (Rule::Items { from, part }, Value::Array(items)) => {
                self.each(items.iter().enumerate().skip(*from).map(|(index, item)| (index, *part, item)))
            }
            (Rule::Contains { part: id, least, most }, Value::Array(items)) => {
                self.contains(part, (*id, *least, *most), items)
            }
            (Rule::UniqueItems, Value::Array(items)) => self.unique(part, items),
            (Rule::Fields { named, patterns, others }, Value::Object(fields)) => {
                let mut fits = true;
                for (name, value) in fields {
                    if !self.spend(1 + patterns.len()) {
                        return false;
                    }
                    let known = named.get(name).copied();
                    let matched = matching(patterns, name);
                    let other = others.filter(|_| known.is_none() && matched.is_empty());
                    for id in known.into_iter().chain(matched).chain(other) {
                        fits &= self.inner(name, id, value);
                    }
                }
                fits
            }
            (Rule::FieldNames(id), Value::Object(fields)) => {
                let mut fits = true;
                for name in fields.keys() {
                    fits &= self.inner(name, *id, &Value::String(name.clone()));
                }
                fits
            }
            (Rule::Required(names), Value::Object(fields)) => {
                self.required(part, "required", names, fields, || "is required".to_owned())
            }
            (Rule::RequiredWith(needs), Value::Object(fields)) => {
                let mut fits = true;
                for (name, names) in needs.iter().filter(|(name, _)| fields.contains_key(name)) {
                    let why = || format!("is required when there is {name}");
                    fits &= self.required(part, "dependentRequired", names, fields, why);
                }
                fits
            }
            (Rule::Ref(id), _) => self.part(*id, value),
            (Rule::AllOf(parts), _) => {
                let mut fits = true;
                for id in parts {
                    fits &= self.part(*id, value);
                }
                fits
            }
            (Rule::AnyOf(parts), _) => {
                parts.iter().any(|id| self.would_fit(*id, value))
                    || self.none_fits(part, "anyOf", parts, value)
            }
            (Rule::OneOf(parts), _) => {
                let fitting = parts.iter().filter(|id| self.would_fit(**id, value)).count();
                match fitting {
                    0 => self.none_fits(part, "oneOf", parts, value),
                    1 => true,
                    several => self.fail(part, "oneOf", || {
                        format!("must fit only one of the {} alternatives, and fits {several}", parts.len())
                    }),
                }
            }
            (Rule::Not(id), _) => {
                !self.would_fit(*id, value)
                    || self.fail(part, "not", || "must not fit this schema".to_owned())
            }
            (Rule::If { when, then, otherwise }, _) => {
                let applied = if self.would_fit(*when, value) { then } else { otherwise };
                applied.is_none_or(|id| self.part(id, value))
            }
            // A rule about another type of value asks nothing of this one.
            _ => true,
        }
    }

    fn each<'v>(&mut self, items: impl Iterator<Item = (usize, usize, &'v Value)>) -> bool {
        let mut fits = true;
        for (index, id, item) in items {
            fits &= self.inner(&index.to_string(), id, item);
            if self.stopped.is_some() {
                return false;
            }
        }
        fits
    }

    fn count(&mut self, part: &Part, count: Count, value: &Value) -> bool {
        let (found, things) = match (count.of, value) {
            (Kind::String, Value::String(text)) => (text.chars().count(), "characters"),
            (Kind::Array, Value::Array(items)) => (items.len(), "items"),
            (Kind::Object, Value::Object(fields)) => (fields.len(), "fields"),
            _ => return true,
        };
        let many = found as u64;
        let (fits, side) =
            if count.least { (many >= count.limit, "at least") } else { (many <= count.limit, "at most") };
        fits || self.fail(part, count.keyword, || {
            format!("must have {side} {} {things}, and has {found}", count.limit)
        })
    }

    fn contains(
        &mut self,
        part: &Part,
        (id, least, most): (usize, u64, Option<u64>),
        items: &[Value],
    ) -> bool {
        let found = items.iter().filter(|item| self.would_fit(id, item)).count() as u64;
        if found < least {
            let keyword = if least == 1 { "contains" } else { "minContains" };
            return self.fail(part, keyword, || {
                format!("must have at least {least} items that fit, and has {found}")
            });
        }
        match most {
            Some(most) if found > most => self.fail(part, "maxContains", || {
                format!("must have at most {most} items that fit, and has {found}")
            }),
            _ => true,
        }
    }

    fn unique(&mut self, part: &Part, items: &[Value]) -> bool {
        let mut seen = HashSet::with_capacity(items.len());
        for (index, item) in items.iter().enumerate() {
            let mut key = String::new();
            write_key(item, &mut key);
            if !seen.insert(key) {
                return self.fail_at(&index.to_string(), part, "uniqueItems", || {
                    "must not repeat an item that came before".to_owned()
                });
            }
        }
        true
    }

    fn required(
        &mut self,
        part: &Part,
        keyword: &'static str,
        names: &[String],
        fields: &Map<String, Value>,
        why: impl Fn() -> String,
    ) -> bool {
        let mut fits = true;
        for name in names.iter().filter(|name| !fields.contains_key(*name)) {
            fits &= self.fail_at(name, part, keyword, &why);
        }
        fits
    }

    /// No alternative fits. When the type of the value leaves only one of them, as in "an
    /// address or null", what is wrong is what that one says; otherwise, that none does.
    fn none_fits(&mut self, part: &Part, keyword: &'static str, parts: &[usize], value: &Value) -> bool {
        let mut meant = parts.iter().copied().filter(|id| self.type_fits(*id, value));
        match (meant.next(), meant.next()) {
            (Some(only), None) => self.part(only, value),
            _ => self.fail(part, keyword, || format!("must fit one of the {} alternatives", parts.len())),
        }
    }

    /// Whether `value` is of a type the part `id` takes, as far as it says one.
    fn type_fits(&self, mut id: usize, value: &Value) -> bool {
        loop {
            let mut next = None;
            for rule in &self.parts[id].rules {
                match rule {
                    Rule::Type(kinds) if !kinds.iter().any(|kind| kind.takes(Kind::of(value))) => {
                        return false;
                    }
                    Rule::Never(_) => return false,
                    Rule::Ref(to) => next = Some(*to),
                    _ => {}
                }
            }
            match next {
                Some(to) => id = to,
                None => return true,
            }
        }
    }
}

/// The schemas of the patterns `name` matches.
fn matching(patterns: &[(Regex, usize)], name: &str) -> Vec<usize> {
    patterns.iter().filter(|(pattern, _)| pattern.is_match(name)).map(|(_, id)| *id).collect()
}

fn within(end: End, value: Amount, limit: Amount) -> bool {
    match (end, value.compare(limit)) {
        (_, None) => false,
        (End::Minimum, Some(order)) => order != Ordering::Less,
        (End::ExclusiveMinimum, Some(order)) => order == Ordering::Greater,
        (End::Maximum, Some(order)) => order != Ordering::Greater,
        (End::ExclusiveMaximum, Some(order)) => order == Ordering::Less,
    }
}

fn bound(end: End, limit: Amount) -> String {
    let side = match end {
        End::Minimum => "at least",
        End::ExclusiveMinimum => "more than",
        End::Maximum => "at most",
        End::ExclusiveMaximum => "less than",
    };
    format!("{side} {}", written(limit))
}

fn written(amount: Amount) -> String {
    match amount {
        Amount::Whole(whole) => whole.to_string(),
        Amount::Real(real) => real.to_string(),
    }
}

fn kinds_named(kinds: &[Kind]) -> String {
    kinds.iter().map(|kind| kind.name()).collect::<Vec<_>>().join(" or ")
}

/// `value` as JSON, cut when it is long.
fn shortened(value: &Value) -> String {
    let text = value.to_string();
    match text.char_indices().nth(LISTED_LETTERS) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn listed(values: &[Value]) -> String {
    let mut said: Vec<String> = values.iter().take(LISTED).map(shortened).collect();
    if values.len() > LISTED {
        said.push(format!("{} more", values.len() - LISTED));
    }
    said.join(", ")
}
