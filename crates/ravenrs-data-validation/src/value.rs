//! JSON values as JSON Schema sees them: their types, when two are the same, how numbers
//! compare, how big a value is, and the paths that point into one.

use std::cmp::Ordering;

use serde_json::{Number, Value};

/// A type JSON Schema names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Array,
    Object,
}

impl Kind {
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "null" => Self::Null,
            "boolean" => Self::Boolean,
            "integer" => Self::Integer,
            "number" => Self::Number,
            "string" => Self::String,
            "array" => Self::Array,
            "object" => Self::Object,
            _ => return None,
        })
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Array => "array",
            Self::Object => "object",
        }
    }

    /// The narrowest type of `value`: a number with no fraction is an integer, even when it is
    /// written `1.0`.
    pub(crate) fn of(value: &Value) -> Self {
        match value {
            Value::Null => Self::Null,
            Value::Bool(_) => Self::Boolean,
            Value::Number(number) => match Amount::of(number) {
                Amount::Whole(_) => Self::Integer,
                Amount::Real(real) if real.fract() == 0.0 => Self::Integer,
                Amount::Real(_) => Self::Number,
            },
            Value::String(_) => Self::String,
            Value::Array(_) => Self::Array,
            Value::Object(_) => Self::Object,
        }
    }

    /// Whether a value of the type `found` is of this one: an integer is a number too.
    pub(crate) fn takes(self, found: Self) -> bool {
        self == found || (self == Self::Number && found == Self::Integer)
    }
}

/// A number by what it is worth, not by how it is written: `1` and `1.0` are the same.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Amount {
    Whole(i128),
    Real(f64),
}

impl Amount {
    /// Above this a `f64` with no fraction may not fit an `i128`.
    const WHOLE_BELOW: f64 = 1e38;

    pub(crate) fn of(number: &Number) -> Self {
        if let Some(whole) = number.as_i64() {
            return Self::Whole(i128::from(whole));
        }
        if let Some(whole) = number.as_u64() {
            return Self::Whole(i128::from(whole));
        }
        let real = number.as_f64().unwrap_or(f64::NAN);
        if real.fract() == 0.0 && real.abs() < Self::WHOLE_BELOW {
            Self::Whole(real as i128)
        } else {
            Self::Real(real)
        }
    }

    fn real(self) -> f64 {
        match self {
            Self::Whole(whole) => whole as f64,
            Self::Real(real) => real,
        }
    }

    pub(crate) fn compare(self, other: Self) -> Option<Ordering> {
        match (self, other) {
            (Self::Whole(a), Self::Whole(b)) => Some(a.cmp(&b)),
            _ => self.real().partial_cmp(&other.real()),
        }
    }

    /// Whether it is `step` a whole number of times. Fractions are not exact in binary, so
    /// 19.99 counts as a multiple of 0.01.
    pub(crate) fn is_multiple_of(self, step: Self) -> bool {
        if let (Self::Whole(value), Self::Whole(step)) = (self, step) {
            return step != 0 && value % step == 0;
        }
        let times = self.real() / step.real();
        times.is_finite() && (times - times.round()).abs() <= times.abs() * f64::EPSILON * 4.0
    }
}

/// Whether two values are the same to JSON Schema: numbers by what they are worth, objects
/// whatever the order of their fields.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => Amount::of(a) == Amount::of(b),
        (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b)),
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(name, a)| b.get(name).is_some_and(|b| same(a, b)))
        }
        _ => a == b,
    }
}

/// Writes `value` so that two values [`same`] to JSON Schema are written the same.
pub(crate) fn write_key(value: &Value, out: &mut String) {
    match value {
        Value::Number(number) => match Amount::of(number) {
            Amount::Whole(whole) => out.push_str(&whole.to_string()),
            Amount::Real(real) => out.push_str(&real.to_string()),
        },
        Value::Array(items) => {
            out.push('[');
            for item in items {
                write_key(item, out);
                out.push(',');
            }
            out.push(']');
        }
        Value::Object(fields) => {
            let mut fields: Vec<(&String, &Value)> = fields.iter().collect();
            fields.sort_unstable_by_key(|(name, _)| *name);
            out.push('{');
            for (name, value) in fields {
                out.push_str(&Value::String(name.clone()).to_string());
                out.push(':');
                write_key(value, out);
                out.push(',');
            }
            out.push('}');
        }
        other => out.push_str(&other.to_string()),
    }
}

/// How a value goes past the limits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Excess {
    Depth,
    Size,
}

/// Goes over `value` while at most `depth` arrays and objects are one inside the other, taking
/// its size from `left`: one for each value, and one for each byte of its texts and names.
pub(crate) fn measure(value: &Value, depth: usize, left: &mut usize) -> Result<(), Excess> {
    let mut take = |size: usize| -> Result<(), Excess> {
        *left = left.checked_sub(size).ok_or(Excess::Size)?;
        Ok(())
    };
    match value {
        Value::String(text) => take(1 + text.len())?,
        _ => take(1)?,
    }
    if let Value::Object(fields) = value {
        for name in fields.keys() {
            take(name.len())?;
        }
    }
    match value {
        Value::Array(items) => {
            let depth = depth.checked_sub(1).ok_or(Excess::Depth)?;
            items.iter().try_for_each(|item| measure(item, depth, left))
        }
        Value::Object(fields) => {
            let depth = depth.checked_sub(1).ok_or(Excess::Depth)?;
            fields.values().try_for_each(|field| measure(field, depth, left))
        }
        _ => Ok(()),
    }
}

/// Adds a step to a JSON Pointer, escaped as it asks.
pub(crate) fn push_step(path: &mut String, step: &str) {
    path.push('/');
    for letter in step.chars() {
        match letter {
            '~' => path.push_str("~0"),
            '/' => path.push_str("~1"),
            other => path.push(other),
        }
    }
}

/// `path` with one more step.
pub(crate) fn with_step(path: &str, step: &str) -> String {
    let mut path = path.to_owned();
    push_step(&mut path, step);
    path
}
