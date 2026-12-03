//! A schema after it was read: its parts in a list, each with its rules, and each rule that
//! applies another schema knowing its place in the list.

use std::collections::BTreeMap;

use regex_lite::Regex;
use serde_json::Value;

use crate::value::{Amount, Kind};

/// A schema inside the schema: the whole, a property's, an alternative.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    /// Where it is in the schema, as a JSON Pointer.
    pub path: String,
    pub rules: Vec<Rule>,
    /// How much work its own rules are, against the limit of checks.
    pub weight: usize,
}

/// The end a number is held at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum End {
    Minimum,
    ExclusiveMinimum,
    Maximum,
    ExclusiveMaximum,
}

impl End {
    pub(crate) fn keyword(self) -> &'static str {
        match self {
            Self::Minimum => "minimum",
            Self::ExclusiveMinimum => "exclusiveMinimum",
            Self::Maximum => "maximum",
            Self::ExclusiveMaximum => "exclusiveMaximum",
        }
    }
}

/// A limit on how many characters, items or fields there are.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Count {
    pub keyword: &'static str,
    pub of: Kind,
    pub least: bool,
    pub limit: u64,
}

#[derive(Clone, Debug)]
pub(crate) enum Rule {
    /// The schema `false`, under this keyword: nothing fits.
    Never(&'static str),
    Type(Vec<Kind>),
    Enum(Vec<Value>),
    Const(Value),
    MultipleOf(Amount),
    Bound(End, Amount),
    Count(Count),
    Pattern(Regex),
    /// The first items, each with its schema.
    PrefixItems(Vec<usize>),
    /// The items from `from` on.
    Items {
        from: usize,
        part: usize,
    },
    Contains {
        part: usize,
        least: u64,
        most: Option<u64>,
    },
    UniqueItems,
    /// `properties`, `patternProperties` and `additionalProperties`, which work together.
    Fields {
        named: BTreeMap<String, usize>,
        patterns: Vec<(Regex, usize)>,
        others: Option<usize>,
    },
    FieldNames(usize),
    Required(Vec<String>),
    /// With the first field, the others are needed too.
    RequiredWith(Vec<(String, Vec<String>)>),
    Ref(usize),
    AllOf(Vec<usize>),
    AnyOf(Vec<usize>),
    OneOf(Vec<usize>),
    Not(usize),
    If {
        when: usize,
        then: Option<usize>,
        otherwise: Option<usize>,
    },
}

impl Rule {
    /// The schemas it applies to the same value, rather than to something inside it.
    pub(crate) fn in_place(&self) -> Vec<usize> {
        match self {
            Self::Ref(part) | Self::Not(part) => vec![*part],
            Self::AllOf(parts) | Self::AnyOf(parts) | Self::OneOf(parts) => parts.clone(),
            Self::If { when, then, otherwise } => {
                [Some(*when), *then, *otherwise].into_iter().flatten().collect()
            }
            _ => Vec::new(),
        }
    }

    /// How much work it is by itself.
    pub(crate) fn weight(&self) -> usize {
        match self {
            Self::Enum(values) => 1 + values.len(),
            Self::Required(names) => 1 + names.len(),
            Self::RequiredWith(needs) => 1 + needs.iter().map(|(_, names)| 1 + names.len()).sum::<usize>(),
            _ => 1,
        }
    }
}
