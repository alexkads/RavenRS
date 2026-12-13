//! How much of a machine a build takes: what a pipeline declares and the sizes people write.
//!
//! # Its role
//!
//! A machine that runs more than one build at once has to know which go together (#1162). A pipeline
//! says how many cores and how much memory its builds take, the server and its agents say how much
//! they have, and the queue lets in what fits.
//!
//! # How it works
//!
//! - [`Resources`] is one line of `resources` in `.rpw.toml`: the cores, the memory and, when the
//!   parameters of the build change them, the [`Condition`] it holds for. The first line that holds
//!   is the one that counts ([`Weight::of`]).
//! - The weight is worked out when the build is asked for, so a condition on the machine has nothing
//!   to say here and the format refuses it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::Condition;

/// The parameter of a step in a branch of `parallel`: how many branches share the cores of the build.
pub const SHARE_KEY: &str = "$share";

/// The variables every step gets with the cores its build may use: the ones of cargo, of nextest,
/// and the one any script may read.
pub const CORES_VARIABLES: [&str; 3] = ["RPW_NUCLEOS", "CARGO_BUILD_JOBS", "NEXTEST_TEST_THREADS"];

/// What the builds of a pipeline take, for the parameters `when` holds for.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resources {
    /// The condition on the parameters, as [`Condition::text`] has it; none holds always.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<String>,
    /// How many cores.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu: Option<u32>,
    /// How much memory, in bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
}

/// How much of a machine one build takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weight {
    /// How many cores.
    pub cpu: u32,
    /// How much memory, in bytes.
    pub memory_bytes: u64,
}

impl Default for Weight {
    /// What a build that declares nothing takes: one core and no memory.
    fn default() -> Self {
        Self { cpu: 1, memory_bytes: 0 }
    }
}

impl Weight {
    /// What a build with `parameters` takes, by the first of `declared` that holds; `None` when none
    /// does.
    pub fn of(declared: &[Resources], parameters: &Value) -> Option<Self> {
        let machine = BTreeMap::new();
        let holds = |one: &&Resources| {
            one.when.as_deref().is_none_or(|text| {
                Condition::parse(text).is_ok_and(|condition| condition.holds(parameters, &machine))
            })
        };
        declared
            .iter()
            .find(holds)
            .map(|one| Self { cpu: one.cpu.unwrap_or(1).max(1), memory_bytes: one.memory_bytes.unwrap_or(0) })
    }
}

/// A size as people write it: `512M`, `8G`, `1.5G`, `2048` (bytes), `20GB`.
pub fn parse_size(text: &str) -> Option<u64> {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let text = text.trim().to_ascii_uppercase();
    let text = text.strip_suffix('B').unwrap_or(&text);
    let (number, unit) = match text.chars().last()? {
        'K' => (&text[..text.len() - 1], 1024.0),
        'M' => (&text[..text.len() - 1], 1024.0 * 1024.0),
        'G' => (&text[..text.len() - 1], GB),
        'T' => (&text[..text.len() - 1], GB * 1024.0),
        _ => (text, 1.0),
    };
    let number: f64 = number.trim().replace(',', ".").parse().ok()?;
    (number.is_finite() && number >= 0.0).then(|| (number * unit).round() as u64)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_first_line_whose_condition_holds_is_the_weight() {
        let declared = [
            Resources { when: Some("params.MODO == 'lint'".into()), cpu: Some(2), memory_bytes: None },
            Resources { when: None, cpu: Some(8), memory_bytes: Some(6 << 30) },
        ];
        assert_eq!(
            Weight::of(&declared, &json!({ "MODO": "lint" })),
            Some(Weight { cpu: 2, memory_bytes: 0 })
        );
        assert_eq!(
            Weight::of(&declared, &json!({ "MODO": "pr" })),
            Some(Weight { cpu: 8, memory_bytes: 6 << 30 })
        );
        assert_eq!(Weight::of(&declared[..1], &json!({})), None);
        assert_eq!(Weight::of(&[], &json!({})), None);
        assert_eq!(Weight::default(), Weight { cpu: 1, memory_bytes: 0 });
    }

    #[test]
    fn sizes_are_read_as_people_write_them() {
        assert_eq!(parse_size("512M"), Some(512 << 20));
        assert_eq!(parse_size("1,5G"), Some(3 << 29));
        assert_eq!(parse_size("20GB"), Some(20 << 30));
        assert_eq!(parse_size("muito"), None);
        assert_eq!(parse_size("-1G"), None);
    }
}
