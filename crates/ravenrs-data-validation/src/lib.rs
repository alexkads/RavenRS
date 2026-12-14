#![doc = include_str!("../README.md")]

mod check;
#[cfg(feature = "flows")]
mod flows;
mod read;
mod rules;
mod value;

#[cfg(feature = "flows")]
pub use flows::{Validate, with_validation};
use serde_json::Value;

/// The dialect the schemas are read in. A schema that names another in `$schema` is refused.
pub const DIALECT: &str = "https://json-schema.org/draft/2020-12/schema";

/// The [`Violation::keyword`] of a check that stopped at one of the [`Limits`].
pub const LIMITS: &str = "limits";

/// How deep, how large and how much work, so that neither a schema nor a value written by
/// someone else takes the machine.
///
/// ```
/// use ravenrs_data_validation::Limits;
///
/// let small = Limits { depth: 16, value_size: 64 * 1024, ..Limits::default() };
/// assert_eq!(small.violations, 100);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How many arrays and objects may be one inside the other, in the schema and in the value
    /// (64).
    pub depth: usize,
    /// The largest schema: one for each value in it and one for each byte of its texts and
    /// names (256 Ki).
    pub schema_size: usize,
    /// The largest value, counted the same way (16 Mi).
    pub value_size: usize,
    /// How many rules one check may apply (10 million). Alternatives inside alternatives can
    /// ask for far more than the size of the schema suggests.
    pub checks: usize,
    /// How many violations one check lists (100). It stops at the last one.
    pub violations: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 64,
            schema_size: 256 * 1024,
            value_size: 16 * 1024 * 1024,
            checks: 10_000_000,
            violations: 100,
        }
    }
}

/// Why a schema was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum SchemaError {
    /// It uses a keyword that is not in the dialect read here. Leaving it aside would let
    /// through what it was written to stop.
    Unsupported {
        /// Where the schema that uses it is, as a JSON Pointer; empty for the whole schema.
        path: String,
        /// The keyword.
        keyword: String,
    },
    /// Something in it does not say what the dialect asks.
    Wrong {
        /// Where, as a JSON Pointer; empty for the whole schema.
        path: String,
        /// What is wrong.
        why: String,
    },
    /// It has more levels than [`Limits::depth`].
    TooDeep {
        /// The limit.
        limit: usize,
    },
    /// It is larger than [`Limits::schema_size`].
    TooLarge {
        /// The limit.
        limit: usize,
    },
}

/// A path as it is said to a person.
fn shown(path: &str) -> &str {
    if path.is_empty() { "(the whole)" } else { path }
}

impl std::fmt::Display for SchemaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unsupported { path, keyword } => {
                write!(f, "{}: the keyword {keyword} is not supported", shown(path))?;
                match keyword.as_str() {
                    "definitions" => f.write_str("; write $defs"),
                    "format" => f.write_str("; write a pattern"),
                    "dependencies" => f.write_str("; write dependentRequired"),
                    "additionalItems" => f.write_str("; write prefixItems and items"),
                    _ => Ok(()),
                }
            }
            Self::Wrong { path, why } => write!(f, "{}: {why}", shown(path)),
            Self::TooDeep { limit } => {
                write!(f, "the schema has more than {limit} levels one inside the other")
            }
            Self::TooLarge { limit } => write!(f, "the size of the schema is over the limit of {limit}"),
        }
    }
}

impl std::error::Error for SchemaError {}

/// One thing in a value that the schema does not allow.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Violation {
    /// Where in the value, as a JSON Pointer such as `/customer/name` or `/items/2`; empty for
    /// the whole value. Of a field that is missing, it is the path the field would have.
    pub path: String,
    /// The rule it breaks, as a JSON Pointer into the schema.
    pub schema_path: String,
    /// The keyword of that rule, such as `required`, or [`LIMITS`].
    pub keyword: &'static str,
    /// What is wrong with it, to go after the path.
    pub message: String,
}

impl std::fmt::Display for Violation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", shown(&self.path), self.message)
    }
}

/// A schema ready to check values. Reading it is the slow part, so keep it for many values.
#[derive(Clone, Debug)]
pub struct Schema {
    parts: Vec<rules::Part>,
    limits: Limits,
}

impl Schema {
    /// Reads a schema, with the default [`Limits`].
    pub fn new(schema: &Value) -> Result<Self, SchemaError> {
        Self::with_limits(schema, Limits::default())
    }

    /// Reads a schema, holding it and the values it checks to `limits`.
    pub fn with_limits(schema: &Value, limits: Limits) -> Result<Self, SchemaError> {
        Ok(Self { parts: read::read(schema, &limits)?, limits })
    }

    /// Checks `value`, and says everything that is wrong with it. A check that stops at one of
    /// the limits is never an approval: it is one violation whose keyword is [`LIMITS`].
    pub fn validate(&self, value: &Value) -> Result<(), Vec<Violation>> {
        check::check(&self.parts, &self.limits, value)
    }

    /// Whether `value` fits.
    pub fn accepts(&self, value: &Value) -> bool {
        self.validate(value).is_ok()
    }
}
