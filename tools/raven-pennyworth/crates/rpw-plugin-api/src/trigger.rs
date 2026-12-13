//! When a build is asked for: the [`Trigger`] point, and what it asks the core.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::CiError;

/// A build asked for: of which job, with what, why and how soon.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BuildRequest {
    /// The job, by its path: `apps/site`.
    pub job: String,
    /// The values of its parameters, by name.
    pub parameters: Map<String, Value>,
    /// Why, in words: "pedido pela API", "push em main".
    pub cause: String,
    /// Who asked, when a person or a key did.
    pub actor: Option<String>,
    /// Builds of a higher priority leave the queue first.
    pub priority: i32,
    /// What the build is for, in words (#1214): "confere a correção do login". The job's own
    /// description stands in when it is not said; at most [`OBJECTIVE_MAX`] letters.
    #[serde(default)]
    pub objective: Option<String>,
    /// The one machine it may run on (#1216), when whoever asked chose it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on: Option<String>,
    /// How its machine is chosen (#1216), over what the job says: `fastest`, `local-first`,
    /// `spread` or `stay`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub placement: Option<String>,
}

/// The most letters the objective of a build takes.
pub const OBJECTIVE_MAX: usize = 200;

/// The objective `text` trimmed, `None` when empty; refused when longer than [`OBJECTIVE_MAX`].
pub fn objective_of(text: &str) -> Result<Option<String>, CiError> {
    let text = text.trim();
    let letters = text.chars().count();
    if letters > OBJECTIVE_MAX {
        return Err(CiError::settings(
            "objective",
            format!("tem {letters} caracteres; o máximo é {OBJECTIVE_MAX}"),
        ));
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// The objective `text` trimmed and cut at [`OBJECTIVE_MAX`] letters: for an objective a trigger
/// writes, which is never refused.
pub fn objective_cut(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= OBJECTIVE_MAX {
        return text.to_owned();
    }
    let mut cut: String = text.chars().take(OBJECTIVE_MAX - 1).collect();
    cut.push('…');
    cut
}

impl BuildRequest {
    /// A build of `job` asked for because of `cause`.
    pub fn new(job: impl Into<String>, cause: impl Into<String>) -> Self {
        Self { job: job.into(), cause: cause.into(), ..Self::default() }
    }

    /// With the parameter `name` at `value`.
    pub fn parameter(mut self, name: impl Into<String>, value: Value) -> Self {
        self.parameters.insert(name.into(), value);
        self
    }

    /// Asked for by `actor`.
    pub fn by(mut self, actor: impl Into<String>) -> Self {
        self.actor = Some(actor.into());
        self
    }

    /// For `objective` (cut at [`OBJECTIVE_MAX`] letters); nothing when it is empty.
    pub fn objective(mut self, objective: impl AsRef<str>) -> Self {
        let objective = objective_cut(objective.as_ref());
        self.objective = (!objective.is_empty()).then_some(objective);
        self
    }

    /// Running only on `machine`.
    pub fn on(mut self, machine: impl Into<String>) -> Self {
        self.on = Some(machine.into());
        self
    }

    /// Leaving the queue before builds of a lower `priority`.
    pub fn priority(mut self, priority: i32) -> Self {
        self.priority = priority;
        self
    }
}

/// What the core gives a [`Trigger`] to ask for builds with.
pub trait Builds: Send + Sync {
    /// Asks for a build; its number. A build of the same job with the same parameters still in
    /// the queue takes the request instead, and its number is given.
    fn request(&self, request: BuildRequest) -> Result<u64, CiError>;

    /// Looks again at the branches and pull requests of the job of many branches `job`: makes,
    /// keeps and removes its jobs and asks for the builds of what moved; what changed, in words.
    fn scan(&self, job: &str) -> Result<Vec<String>, CiError> {
        Err(CiError::unavailable(format!("este núcleo não varre o job {job}")))
    }
}

/// A way of asking for builds: by hand, by the API, on a schedule, by polling a repository, by a
/// webhook.
///
/// **Its role.** The core never asks for a build by itself: every build comes from a trigger
/// (or from a person, through a route or a command a plugin brings).
///
/// **How it works.** For each job whose pipeline names it, the core calls
/// [`watch`](Self::watch) with the job's settings for it and a [`Builds`] to ask with; when the
/// job changes or is removed, or the plugin is switched off, it calls [`unwatch`](Self::unwatch).
/// A trigger that waits (a schedule) keeps its own thread or timer and asks when the time comes.
///
/// **How to write one.** Check the settings in `watch` and refuse with
/// [`CiError::Settings`] what is wrong, so the job shows it. Keep the `Builds` per job, and drop
/// it in `unwatch`.
pub trait Trigger: Send + Sync {
    /// What a pipeline names it by: `cron`.
    fn id(&self) -> &str;

    /// Starts asking for builds of `job`, by `settings`.
    fn watch(&self, job: &str, settings: &Value, builds: Arc<dyn Builds>) -> Result<(), CiError>;

    /// Stops asking for builds of `job`.
    fn unwatch(&self, job: &str);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_objective_past_200_letters_is_refused_and_one_written_by_a_trigger_is_cut() {
        assert_eq!(objective_of("  ").unwrap(), None);
        assert_eq!(objective_of(" confere o login ").unwrap().as_deref(), Some("confere o login"));
        assert!(objective_of(&"á".repeat(200)).is_ok());
        let refused = objective_of(&"á".repeat(201)).unwrap_err().to_string();
        assert!(refused.contains("201") && refused.contains("200"), "{refused}");
        let cut = BuildRequest::new("a", "b").objective("x".repeat(300)).objective.unwrap();
        assert_eq!(cut.chars().count(), 200);
    }
}
