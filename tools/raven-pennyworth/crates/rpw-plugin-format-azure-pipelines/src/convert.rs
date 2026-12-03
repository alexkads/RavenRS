//! The whole pipeline: from the text of the file to the `.rpw.toml` that does the same.
//!
//! # The order
//!
//! Azure runs a graph of stages, each with a graph of jobs; here there is one graph, of stages. Each
//! job becomes a stage (each leg of a matrix too), and waits for:
//!
//! - the last jobs of the stages its own stage waits for, when it waits for no job;
//! - the jobs it waits for, when it does.
//!
//! What does not run in this build, because of its branch for instance, is decided now and is not
//! in the result: who waited for it waits for what it waited for.

use std::collections::BTreeSet;

use rpw_plugin_api::{ReadFile, variable_name};
use rpw_plugin_format_toml::convert::{
    Container, Conversion, Draft, NoteKind, Outcome, Parameter as Asked, Stage, Step, is_name,
};
use serde_json::{Map, Value as Json};

use crate::job::{Job, Notes, Shared};
use crate::names::{Known, Names, missing};
use crate::plan::{
    JobPlan, Keys, OF_THE_JOB, Part, Pool, StagePlan, entry, give, own_names, stages, text, variables,
};
use crate::steps::PREPARE;
use crate::tasks::{kept, would_publish};
use crate::template::{Parameter, Site, expand};
use crate::variables::{Origin, Settings, Source, predefined};
use crate::yaml::{At, Entry, Kind, Node, parse};

/// A pipeline to convert, and for what.
pub struct Request<'a> {
    /// The path of the file from the root of the repository.
    pub file: &'a str,
    /// Reads the other files of the repository, for the templates.
    pub files: Option<&'a ReadFile<'a>>,
    /// What is built.
    pub origin: Origin,
    /// What the person gave for the parameters.
    pub parameters: &'a Map<String, Json>,
    /// What `azure` says in the settings of the job.
    pub settings: Settings,
    /// Whether the result is for this build only, and not for a file that stays.
    pub running: bool,
}

impl std::fmt::Debug for Request<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Request")
            .field("file", &self.file)
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl Request<'_> {
    fn origin_in_words(&self) -> String {
        match self.origin.pull {
            Some(number) => format!("o pull request {number}"),
            None => format!("a branch {}", self.origin.branch),
        }
    }
}

/// Converts the pipeline in `text`.
pub fn convert(text: &str, request: &Request<'_>) -> Conversion {
    let header = format!(
        "Convertido de {} por rpw azure converter, para {}: as condições foram decididas para ela.",
        request.file,
        request.origin_in_words()
    );
    let mut notes = Notes::default();
    let tree = match parse(text) {
        Ok(tree) => tree,
        Err(problem) => {
            notes.add(NoteKind::NotConverted, &problem.at, &problem.what, problem.why);
            return Draft::default().write(&header, notes.0);
        }
    };
    let given = predefined(&request.origin, None);
    let mut early: Vec<(String, String)> =
        given.iter().filter(|one| one.early).map(|one| (one.name.to_owned(), one.value.clone())).collect();
    // What the settings give wins over what Azure would, as it does in the rest of the pipeline.
    early.extend(request.settings.variables.iter().filter_map(|(name, source)| match source {
        Source::Text(value) => Some((name.clone(), value.clone())),
        Source::Credential(_) => None,
    }));
    let no_value = |name: &str| {
        let held = request.settings.variables.iter().find(|(known, _)| known.eq_ignore_ascii_case(name));
        if let Some((_, Source::Credential(_))) = held {
            Some(format!("{name} é uma credencial, que só se abre com o build rodando"))
        } else if given.iter().any(|one| one.name.eq_ignore_ascii_case(name)) {
            Some(format!("{name} só se sabe com o build rodando, e isto se decide antes"))
        } else {
            missing(name)
        }
    };
    let site = Site {
        file: request.file,
        files: request.files,
        given: request.parameters,
        variables: &early,
        missing: &no_value,
    };
    let expanded = expand(&tree, &site);
    if !expanded.problems.is_empty() {
        for problem in expanded.problems {
            notes.add(NoteKind::NotConverted, &problem.at, &problem.what, problem.why);
        }
        return Draft::default().write(&header, notes.0);
    }
    let mut whole = Whole {
        request,
        shared: Shared {
            settings: &request.settings,
            files: request.files,
            decided_for: (!request.running).then(|| request.origin_in_words()),
            notes,
            artifacts: false,
            junit: Vec::new(),
            planned: 0,
        },
        draft: Draft::default(),
        folders: false,
        first: Vec::new(),
        used: BTreeSet::new(),
    };
    whole.parameters(&expanded.parameters);
    whole.root(&expanded.root);
    whole.draft.write(&header, whole.shared.notes.0)
}

const ROOT: Keys = Keys {
    of: "um pipeline",
    read: &["variables", "pool", "stages", "jobs", "steps", "resources"],
    ignored: &[
        ("name", "aqui o número do build é o nome dele"),
        ("trigger", "quando o job roda se diz nos ajustes dele"),
        ("pr", "quando o job roda se diz nos ajustes dele"),
        ("schedules", "quando o job roda se diz nos ajustes dele"),
        ("lockBehavior", "quem espera quem se diz nos ajustes do job"),
        ("appendCommitMessageToRunName", "aqui o número do build é o nome dele"),
    ],
    refused: &[("extends", "o pipeline inteiro vem de um modelo, e isto ainda não se converte")],
};

const RUN_ONCE: Keys = Keys {
    of: "runOnce",
    read: &["deploy"],
    ignored: &[],
    refused: &[
        ("preDeploy", "ponha os passos dele no começo de deploy"),
        ("routeTraffic", "ponha os passos dele no fim de deploy"),
        ("postRouteTraffic", "ponha os passos dele no fim de deploy"),
        ("on", "ponha num job que espera este, com condition: failed() ou succeeded()"),
    ],
};

const DEPLOY: Keys = Keys { of: "deploy", read: &["steps", "pool"], ignored: &[], refused: &[] };

/// What was decided of a stage.
struct Run {
    /// When it runs; `None` when it does not.
    when: Option<Outcome>,
    /// The same for each job.
    jobs: Vec<Option<Outcome>>,
    /// Whether everything up to its end succeeds when nothing fails.
    clean: bool,
}

/// Who waits for whom, once what does not run is out.
struct Waits {
    /// The ones that run and that each waits for directly.
    direct: Vec<BTreeSet<usize>>,
    /// The ones that run and that each comes after.
    above: Vec<BTreeSet<usize>>,
}

impl Waits {
    fn new<'n>(needs: impl Iterator<Item = &'n Vec<usize>>, runs: impl Fn(usize) -> bool) -> Self {
        let mut waits = Self { direct: Vec::new(), above: Vec::new() };
        for needs in needs {
            let mut direct = BTreeSet::new();
            for need in needs {
                if runs(*need) {
                    direct.insert(*need);
                } else if let Some(instead) = waits.direct.get(*need) {
                    direct.extend(instead.iter().copied());
                }
            }
            let mut above = direct.clone();
            for need in &direct {
                above.extend(waits.above.get(*need).into_iter().flatten().copied());
            }
            waits.direct.push(direct);
            waits.above.push(above);
        }
        waits
    }

    fn direct(&self, at: usize) -> BTreeSet<usize> {
        self.direct.get(at).cloned().unwrap_or_default()
    }

    fn above(&self, at: usize) -> BTreeSet<usize> {
        self.above.get(at).cloned().unwrap_or_default()
    }
}

struct Whole<'r, 'a> {
    request: &'r Request<'a>,
    shared: Shared<'r>,
    draft: Draft,
    /// Whether a step uses the folders of Azure.
    folders: bool,
    /// The stages of the draft that wait for none.
    first: Vec<usize>,
    /// The names of the stages of the draft.
    used: BTreeSet<String>,
}

impl Whole<'_, '_> {
    fn refuse(&mut self, at: &At, what: &str, why: impl Into<String>) {
        self.shared.notes.add(NoteKind::NotConverted, at, what, why);
    }

    fn ignore(&mut self, at: &At, what: &str, why: impl Into<String>) {
        self.shared.notes.add(NoteKind::Ignored, at, what, why);
    }

    fn warn(&mut self, at: &At, what: &str, why: impl Into<String>) {
        self.shared.notes.add(NoteKind::Warning, at, what, why);
    }

    /// What is asked of who starts the build; a file that stays has the values in it.
    fn parameters(&mut self, known: &[(Parameter, Node)]) {
        for (parameter, value) in known {
            let Parameter { at, name, .. } = parameter;
            if !self.request.running {
                let value =
                    value.text().map_or_else(|| value.word().to_owned(), |text| format!("\"{text}\""));
                self.warn(
                    at,
                    name,
                    format!("o arquivo convertido fica com o valor {value}; para outro, converta de novo"),
                );
                continue;
            }
            let written = parameter.default.as_ref().and_then(Node::text);
            let kind = match parameter.kind.as_str() {
                "boolean" => "bool",
                "string" | "number" if parameter.values.is_empty() => "text",
                "string" | "number" => "choice",
                kind => {
                    self.warn(
                        at,
                        name,
                        format!("um parâmetro {kind} não se dá ao pedir o build: fica com o padrão"),
                    );
                    continue;
                }
            };
            if !is_name(name) {
                self.warn(at, name, "aqui um parâmetro tem letras, números e _: fica com o padrão");
                continue;
            }
            if written.is_none() {
                self.warn(at, name, "não tem padrão: um build que ninguém pediu à mão começa sem valor");
            }
            let default = written.map(|text| match kind {
                "bool" => Json::Bool(text.trim().eq_ignore_ascii_case("true")),
                _ => Json::String(text.to_owned()),
            });
            self.draft.parameters.push(Asked {
                name: name.clone(),
                kind,
                default,
                description: parameter.label.clone(),
                choices: parameter.values.clone(),
            });
        }
    }

    fn root(&mut self, root: &Node) {
        let Some(entries) = root.map() else {
            self.refuse(&root.at, "o arquivo", format!("um pipeline é um mapa, e aqui há {}", root.word()));
            return;
        };
        // In a file with only steps the root is the job too.
        let is_job = root.get("steps").is_some();
        let others = entries.iter().filter(|entry| !(is_job && OF_THE_JOB.contains(&entry.key.as_str())));
        ROOT.check(&mut self.shared, &Node::map_at(&root.at, others.cloned().collect()));
        if let Some(resources) = entry(root, "resources") {
            self.resources(resources);
        }

        let (mut names, mut texts) = (Names::default(), Vec::new());
        for one in predefined(&self.request.origin, None) {
            names.give(one.name, Known::Text(one.value));
        }
        let settings = self.shared.settings;
        for (name, source) in &settings.variables {
            give(&mut names, &mut texts, name, source.clone());
        }
        variables(&mut self.shared, root, &mut names, &mut texts);

        let plan = stages(&mut self.shared, root, &names);
        let runs = self.decide(&plan);
        let label = self.agent(&plan, &runs);
        self.draft.label.clone_from(&label);
        self.environment(label.as_deref(), texts);
        self.stages(&plan, &runs, label.as_deref());
        self.finish();
        if names.is_spent() {
            self.refuse(&root.at, "variables", "as variáveis crescem demais quando uma entra na outra");
        }
    }

    /// The other repositories, containers and pipelines; the repository of the file itself is fine.
    fn resources(&mut self, resources: &Entry) {
        let own = |node: &Node| {
            node.map().is_some_and(|fields| fields.len() == 1) && text(node, "repo") == Some("self")
        };
        if resources.value.is_empty() || resources.value.list().is_some_and(|list| list.iter().all(own)) {
            return;
        }
        self.refuse(
            &resources.at,
            "resources",
            "outros repositórios, contêineres e pipelines não chegam aqui: traga o que precisa num passo",
        );
    }

    /// The variables of the whole build.
    fn environment(&mut self, label: Option<&str>, texts: Vec<(String, String)>) {
        let branch = self.request.origin.pull.is_none() && !self.request.running;
        let mut environment: Vec<(String, String)> = predefined(&self.request.origin, label)
            .into_iter()
            .map(|one| {
                // A file that stays is for other branches too: only the conditions are decided.
                let value = match one.name {
                    "Build.SourceBranch" if branch => "refs/heads/$(BRANCH_NAME)".to_owned(),
                    "Build.SourceBranchName" if branch => "$(BRANCH_NAME)".to_owned(),
                    "Build.DefinitionName" if !self.request.running => "$(JOB_NAME)".to_owned(),
                    _ => one.value,
                };
                (variable_name(one.name), value)
            })
            .collect();
        for (name, value) in texts {
            environment.retain(|(known, _)| *known != name);
            environment.push((name, value));
        }
        self.draft.environment = environment;
    }

    /// When `node` runs, as its condition says or as with none.
    fn when(&mut self, node: &Node, label: &str, names: &Names, whole: bool) -> Option<Outcome> {
        if let Some(condition) = entry(node, "condition")
            && let Some(written) = condition.value.text().map(str::trim).filter(|text| !text.is_empty())
        {
            return Job::new(&mut self.shared, label, names.clone()).condition(
                &condition.at,
                written,
                label,
                whole,
            );
        }
        if !whole {
            self.ignore(&node.at, label, "não roda: espera por algo que não roda neste build");
        }
        whole.then_some(Outcome::Success)
    }

    /// A part that waits for a failure with nothing before it never runs.
    fn with_something_before(
        &mut self,
        when: Option<Outcome>,
        first: bool,
        node: &Node,
        label: &str,
    ) -> Option<Outcome> {
        if first && when == Some(Outcome::Failure) {
            self.ignore(&node.at, label, "não roda: espera por uma falha, e não há nada antes");
            return None;
        }
        when
    }

    /// What runs in this build.
    fn decide(&mut self, plan: &[StagePlan]) -> Vec<Run> {
        let mut runs: Vec<Run> = Vec::new();
        for stage in plan {
            let before = Waits::new(plan.iter().take(runs.len() + 1).map(|stage| &stage.needs), |at| {
                runs.get(at).is_some_and(|run| run.when.is_some())
            });
            let first = before.direct(runs.len()).is_empty();
            let whole = stage.needs.iter().all(|need| runs.get(*need).is_some_and(|run| run.clean));
            let when = self.when(&stage.node, &stage.label, &stage.names, whole);
            let when = self.with_something_before(when, first, &stage.node, &stage.label);
            let mut jobs: Vec<(Option<Outcome>, bool)> = Vec::new();
            if when.is_some() {
                for job in &stage.jobs {
                    let of = |at: &usize| jobs.get(*at).copied().unwrap_or_default();
                    let whole = job.needs.iter().all(|need| of(need).1);
                    let first =
                        Waits::new(stage.jobs.iter().take(jobs.len() + 1).map(|job| &job.needs), |at| {
                            jobs.get(at).is_some_and(|job| job.0.is_some())
                        })
                        .direct(jobs.len())
                        .is_empty();
                    let when = self.when(&job.node, &job.label, &job.names, whole);
                    let when = self.with_something_before(when, first, &job.node, &job.label);
                    jobs.push((when, whole && matches!(when, Some(Outcome::Success | Outcome::Always))));
                }
            }
            let when = when.filter(|_| jobs.iter().any(|job| job.0.is_some()));
            let clean = whole
                && matches!(when, Some(Outcome::Success | Outcome::Always))
                && jobs.iter().any(|job| job.1);
            runs.push(Run { when, jobs: jobs.into_iter().map(|job| job.0).collect(), clean });
        }
        runs
    }

    /// Whether the job is only told of, because it would publish.
    fn is_simulated(&self, job: &JobPlan) -> bool {
        job.deployment && !self.shared.settings.publish
    }

    /// The label of the agent: one, as the build runs whole in one.
    fn agent(&mut self, plan: &[StagePlan], runs: &[Run]) -> Option<String> {
        let mut chosen: Option<String> = None;
        for (stage, run) in plan.iter().zip(runs) {
            for (job, _) in stage.jobs.iter().zip(&run.jobs).filter(|(_, when)| when.is_some()) {
                if self.is_simulated(job) {
                    continue;
                }
                for part in &job.parts {
                    match &part.pool {
                        Err((at, why)) => self.refuse(at, "pool", why.clone()),
                        Ok(pool) => {
                            self.other_system(pool);
                            match (&chosen, &pool.label) {
                                (Some(chosen), Some(label)) if chosen != label => {
                                    let why = format!(
                                        "pede o agente {label}, e antes foi pedido {chosen}: aqui o build inteiro roda num só"
                                    );
                                    self.refuse(&pool.at, &pool.asked, why);
                                }
                                (None, Some(label)) => chosen = Some(label.clone()),
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
        chosen
    }

    fn other_system(&mut self, pool: &Pool) {
        if pool.is_other_system() {
            self.warn(
                &pool.at,
                &pool.asked,
                "os scripts rodam no sistema do agente daqui, que não é Windows",
            );
        }
    }

    /// The stages of the draft.
    fn stages(&mut self, plan: &[StagePlan], runs: &[Run], label: Option<&str>) {
        let runs_stage = |at: usize| runs.get(at).is_some_and(|run| run.when.is_some());
        let outer = Waits::new(plan.iter().map(|stage| &stage.needs), runs_stage);
        let several = plan.len() > 1;
        let only = plan
            .iter()
            .map(|stage| stage.jobs.iter().map(|job| job.parts.len()).sum::<usize>())
            .sum::<usize>()
            == 1;
        // The stages of the draft each job became, by stage and job.
        let mut made: Vec<Vec<Vec<usize>>> = Vec::new();
        let mut inners: Vec<Waits> = Vec::new();
        for (at, (stage, run)) in plan.iter().zip(runs).enumerate() {
            let runs_job = |at: usize| run.jobs.get(at).copied().flatten().is_some();
            let inner = Waits::new(stage.jobs.iter().map(|job| &job.needs), runs_job);
            made.push(vec![Vec::new(); stage.jobs.len()]);
            let Some(mode) = run.when else {
                inners.push(inner);
                continue;
            };
            let before: BTreeSet<usize> = outer
                .direct(at)
                .into_iter()
                .flat_map(|need| last_jobs(need, mode, runs, &made, &inners))
                .collect();
            for (number, job) in stage.jobs.iter().enumerate() {
                let Some(own) = run.jobs.get(number).copied().flatten() else { continue };
                let direct = inner.direct(number);
                let of = |jobs: &BTreeSet<usize>| -> BTreeSet<usize> {
                    jobs.iter().filter_map(|job| made.get(at)?.get(*job)).flatten().copied().collect()
                };
                let (needs, result, only_needs) = if direct.is_empty() {
                    let result = if before.is_empty() { Outcome::Success } else { mode };
                    (before.clone(), result, false)
                } else if before.is_empty() || (mode == Outcome::Success && own == Outcome::Success) {
                    (of(&direct), own, false)
                } else {
                    // What failed before the stage is not for its jobs to look at.
                    (of(&inner.above(number)), own, true)
                };
                for part in &job.parts {
                    let name = self.name(stage, job, part, several);
                    let place = self.draft.stages.len();
                    let above: BTreeSet<usize> = place.checked_sub(1).into_iter().collect();
                    if needs.is_empty() {
                        self.first.push(place);
                    }
                    let named = needs
                        .iter()
                        .filter_map(|need| Some(self.draft.stages.get(*need)?.name.clone()))
                        .collect();
                    let mut stage = self.part(job, part, &name, label, only);
                    stage.needs = (needs != above || only_needs).then_some(named);
                    stage.result = result;
                    stage.only_needs = only_needs;
                    self.draft.stages.push(stage);
                    if let Some(made) = made.get_mut(at).and_then(|jobs| jobs.get_mut(number)) {
                        made.push(place);
                    }
                }
            }
            inners.push(inner);
        }
    }

    /// The name of the stage of the draft, which no other has.
    fn name(&mut self, stage: &StagePlan, job: &JobPlan, part: &Part, several: bool) -> String {
        let mut name = match (several, job.named || stage.jobs.len() > 1) {
            (false, _) => job.label.clone(),
            (true, false) => stage.label.clone(),
            (true, true) => format!("{} / {}", stage.label, job.label),
        };
        if let Some(leg) = &part.leg {
            name = format!("{name} {leg}");
        }
        let mut tried = name.clone();
        let mut times = 1;
        while !self.used.insert(tried.clone()) {
            times += 1;
            tried = format!("{name} ({times})");
        }
        tried
    }

    /// One job, or one leg of its matrix, as a stage.
    fn part(&mut self, plan: &JobPlan, part: &Part, name: &str, label: Option<&str>, only: bool) -> Stage {
        let node = &plan.node;
        let mut names = part.names.clone();
        for one in predefined(&self.request.origin, label).into_iter().filter(|one| one.name == "Agent.OS") {
            names.give(one.name, Known::Text(one.value));
        }
        let simulated = self.is_simulated(plan);
        let container = if simulated { None } else { self.container(node, &names) };
        let list = if simulated { None } else { self.list(plan) };
        let go_on = entry(node, "continueOnError");
        let limit = entry(node, "timeoutInMinutes");

        let mut job = Job::new(&mut self.shared, name, names);
        job.written.clone_from(&part.written);
        job.own = own_names(&part.own);
        job.windows = part.pool.as_ref().is_ok_and(|pool| pool.windows);
        job.container = container.is_some();
        if let Some(go_on) = go_on.filter(|_| !simulated) {
            match job.truth(go_on.value.text().unwrap_or_default()) {
                Ok(false) => {}
                Ok(true) => job.refuse(
                    &go_on.at,
                    "continueOnError",
                    "aqui só um script pode falhar sem falhar o build",
                ),
                Err(why) => job.refuse(&go_on.at, "continueOnError", why),
            }
        }
        let limit = limit.and_then(|limit| {
            Some((&limit.at, job.minutes(limit.value.text().map(str::to_owned), &limit.at)?))
        });
        let mut steps = Vec::new();
        if simulated {
            let place = text(node, "environment").or_else(|| text(node.get("environment")?, "name"));
            let place = place.map(|place| format!(" em {}", job.names.fill(place))).unwrap_or_default();
            steps.push(would_publish(&format!("o deployment {}{place}", plan.label)));
        } else if let Some(list) = list {
            let no_download = |step: &Node| text(step, "download") == Some("none");
            if plan.deployment && !list.list().unwrap_or_default().iter().any(no_download) {
                steps.push(job.bring_step(None, "$(Pipeline.Workspace)"));
            }
            steps.extend(job.steps(&list));
        }
        while steps.first().is_some_and(|step| step.result == Outcome::Failure) {
            let step = steps.remove(0);
            let what = step.name.unwrap_or_else(|| "o primeiro passo".to_owned());
            job.ignored(&node.at, &what, "não roda: espera por uma falha, e não há nada antes no job");
        }
        if steps.is_empty() {
            let mut nothing = Step::sh(if job.windows { "rem" } else { ":" });
            nothing.shell = job.windows.then(|| "cmd".to_owned());
            nothing.name = Some("Nada a fazer aqui".to_owned());
            steps.push(nothing);
        }
        let (mentioned, folders) = (std::mem::take(&mut job.mentioned), job.folders);
        self.folders |= folders;

        let mut env = part.env.clone();
        env.extend(part.own.iter().filter(|(name, _)| mentioned.contains(name)).cloned());
        let mut timeout = None;
        if let Some((at, limit)) = limit.filter(|_| !simulated) {
            if only {
                self.draft.timeout = Some(limit);
            } else {
                self.warn(
                    at,
                    "timeoutInMinutes",
                    "no Azure é o limite do job inteiro; aqui é o de cada passo dele",
                );
                timeout = Some(limit);
            }
        }
        Stage { name: name.to_owned(), env, timeout, container, steps, ..Stage::default() }
    }

    /// The steps of a job; of a `deployment`, the ones of its strategy.
    fn list(&mut self, plan: &JobPlan) -> Option<Node> {
        let node = &plan.node;
        if !plan.deployment {
            let Some(steps) =
                node.get("steps").filter(|steps| steps.list().is_some_and(|list| !list.is_empty()))
            else {
                self.refuse(&node.at, &plan.label, "um job tem steps, uma lista com pelo menos um passo");
                return None;
            };
            return Some(steps.clone());
        }
        self.warn(
            &node.at,
            &plan.label,
            "aqui ninguém aprova antes de publicar, nem há as checagens do ambiente: o deployment roda direto",
        );
        let strategy = node.get("strategy");
        let Some(once) = strategy.and_then(|strategy| strategy.get("runOnce")) else {
            let at = strategy.map_or(&node.at, |strategy| &strategy.at);
            self.refuse(at, "strategy", "de um deployment só se converte runOnce");
            return None;
        };
        RUN_ONCE.check(&mut self.shared, once);
        let deploy = once.get("deploy");
        if let Some(deploy) = deploy {
            DEPLOY.check(&mut self.shared, deploy);
        }
        let Some(steps) =
            deploy.and_then(|deploy| deploy.get("steps")).filter(|steps| steps.list().is_some())
        else {
            self.refuse(&once.at, "runOnce", "falta deploy com steps");
            return None;
        };
        Some(steps.clone())
    }

    /// The image the scripts of the job run in.
    fn container(&mut self, node: &Node, names: &Names) -> Option<Container> {
        let asked = entry(node, "container").filter(|asked| !asked.value.is_empty())?;
        let mut image = None;
        let mut container = Container { image: String::new(), args: None, env: Vec::new() };
        match &asked.value.kind {
            Kind::Scalar { text, .. } => image = Some((asked.at.clone(), text.clone())),
            Kind::Map(fields) => {
                for field in fields {
                    match (field.key.as_str(), field.value.text()) {
                        ("image", Some(text)) => image = Some((field.at.clone(), text.to_owned())),
                        ("options", Some(text)) => container.args = Some(names.fill(text)),
                        ("env", _) => {
                            for one in field.value.map().unwrap_or_default() {
                                let value = names.fill(one.value.text().unwrap_or_default());
                                container.env.push((one.key.clone(), value));
                            }
                        }
                        (key, _) => self.refuse(&field.at, key, "não se converte num contêiner do job"),
                    }
                }
            }
            Kind::List(_) => {}
        }
        let Some((at, image)) = image else {
            self.refuse(&asked.at, "container", "falta a imagem");
            return None;
        };
        match names.decided(&image) {
            Ok(image) => {
                container.image = image;
                Some(container)
            }
            Err(why) => {
                self.refuse(&at, "container", why);
                None
            }
        }
    }

    /// What the whole build has once every stage is known.
    fn finish(&mut self) {
        if self.shared.artifacts {
            self.draft.artifacts = vec![kept()];
        }
        self.draft.junit = std::mem::take(&mut self.shared.junit);
        if self.folders || self.shared.artifacts {
            for place in &self.first {
                if let Some(stage) = self.draft.stages.get_mut(*place) {
                    let mut step = Step::uses(PREPARE, Map::new());
                    step.name = Some("Preparar as pastas do Azure".to_owned());
                    stage.steps.insert(0, step);
                }
            }
        }
    }
}

/// The stages of the draft that end the stage `at`, for one that runs after it with `mode`.
fn last_jobs(
    at: usize,
    mode: Outcome,
    runs: &[Run],
    made: &[Vec<Vec<usize>>],
    inners: &[Waits],
) -> BTreeSet<usize> {
    let (Some(run), Some(made), Some(inner)) = (runs.get(at), made.get(at), inners.get(at)) else {
        return BTreeSet::new();
    };
    // What only runs after a failure is no end for who waits for a success.
    let counts = |when: &Option<Outcome>| match when {
        None => false,
        Some(Outcome::Failure) => mode != Outcome::Success,
        Some(_) => true,
    };
    let jobs: Vec<usize> =
        run.jobs.iter().enumerate().filter(|(_, when)| counts(when)).map(|(job, _)| job).collect();
    let waited = |job: &usize| jobs.iter().any(|other| inner.direct(*other).contains(job));
    jobs.iter().filter(|job| !waited(job)).filter_map(|job| made.get(*job)).flatten().copied().collect()
}
