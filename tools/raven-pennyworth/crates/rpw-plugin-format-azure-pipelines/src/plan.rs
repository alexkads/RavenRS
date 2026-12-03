//! The stages and the jobs of a pipeline, in the order they run, with who waits for whom, the
//! variables each one sees and the agent it asks for.

use std::collections::{BTreeMap, BTreeSet};

use rpw_plugin_api::variable_name;
use rpw_plugin_format_toml::convert::{NoteKind, is_name};

use crate::job::Shared;
use crate::names::{Known, Names, worth};
use crate::variables::{OF_THE_BUILD, Source};
use crate::yaml::{At, Entry, Kind, Node};

/// The image of a pipeline that asks for none.
const USUAL_IMAGE: &str = "ubuntu-latest";

/// The agent a job asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pool {
    /// Where it asks.
    pub at: At,
    /// The image or the pool, as written.
    pub asked: String,
    /// The label of the agent; `None` is any.
    pub label: Option<String>,
    /// Whether the scripts run on Windows.
    pub windows: bool,
}

impl Pool {
    /// Whether the pipeline asks for Windows and gets another system.
    pub fn is_other_system(&self) -> bool {
        self.asked.to_lowercase().starts_with("windows") && !self.windows
    }
}

/// A job, or one leg of its matrix.
#[derive(Clone, Debug)]
pub struct Part {
    /// The leg.
    pub leg: Option<String>,
    /// The variables it sees.
    pub names: Names,
    /// The ones that go in the environment of the stage.
    pub env: Vec<(String, String)>,
    /// The ones whose name no environment holds, by [`variable_name`].
    pub written: BTreeMap<String, String>,
    /// What Azure says of the job itself, by [`variable_name`].
    pub own: Vec<(String, String)>,
    /// The agent, or why there is none.
    pub pool: Result<Pool, (At, String)>,
}

/// A job of a stage.
#[derive(Clone, Debug)]
pub struct JobPlan {
    /// What the person sees.
    pub label: String,
    /// Whether the file gives it a name.
    pub named: bool,
    /// Whether it is a `deployment`.
    pub deployment: bool,
    /// The job in the file.
    pub node: Node,
    /// The jobs of the stage it waits for, by position.
    pub needs: Vec<usize>,
    /// The variables its condition sees.
    pub names: Names,
    /// One, or one for each leg of the matrix.
    pub parts: Vec<Part>,
}

/// A stage.
#[derive(Clone, Debug)]
pub struct StagePlan {
    /// What the person sees.
    pub label: String,
    /// The stage in the file.
    pub node: Node,
    /// The stages it waits for, by position.
    pub needs: Vec<usize>,
    /// The variables its condition sees.
    pub names: Names,
    /// Its jobs, each after the ones it waits for.
    pub jobs: Vec<JobPlan>,
}

/// The entry `key` of `node`.
pub fn entry<'n>(node: &'n Node, key: &str) -> Option<&'n Entry> {
    node.map()?.iter().find(|entry| entry.key == key)
}

/// The text of `key`, when there is one.
pub fn text<'n>(node: &'n Node, key: &str) -> Option<&'n str> {
    node.get(key)?.text().map(str::trim).filter(|text| !text.is_empty())
}

fn refuse(shared: &mut Shared<'_>, at: &At, what: &str, why: impl Into<String>) {
    shared.notes.add(NoteKind::NotConverted, at, what, why);
}

/// What is done with each key of a part of the file.
#[derive(Debug)]
pub struct Keys {
    /// The part: `um job`.
    pub of: &'static str,
    /// The ones read.
    pub read: &'static [&'static str],
    /// The ones with no effect here, and why.
    pub ignored: &'static [(&'static str, &'static str)],
    /// The ones with no counterpart here, and why.
    pub refused: &'static [(&'static str, &'static str)],
}

impl Keys {
    /// Says what is not read of `node`.
    pub fn check(&self, shared: &mut Shared<'_>, node: &Node) {
        for entry in node.map().unwrap_or_default() {
            let key = entry.key.as_str();
            let why = |list: &[(&'static str, &'static str)]| {
                list.iter().find(|(name, _)| *name == key).map(|(_, why)| *why)
            };
            if self.read.contains(&key) {
                continue;
            }
            if let Some(why) = why(self.ignored) {
                shared.notes.add(NoteKind::Ignored, &entry.at, key, why);
            } else if let Some(why) = why(self.refused) {
                refuse(shared, &entry.at, key, why);
            } else {
                refuse(shared, &entry.at, key, format!("não sei o que isto faz em {}", self.of));
            }
        }
    }
}

const STAGE: Keys = Keys {
    of: "um estágio",
    read: &["stage", "displayName", "dependsOn", "condition", "variables", "jobs", "pool"],
    ignored: &[
        ("lockBehavior", "quem espera quem se diz nos ajustes do job"),
        ("isSkippable", "aqui ninguém pula um estágio à mão"),
    ],
    refused: &[
        ("trigger", "aqui um estágio não espera que alguém o comece; use um parâmetro ou outro job"),
        ("templateContext", "só existe com extends"),
    ],
};

const JOB: Keys = Keys {
    of: "um job",
    read: &[
        "job",
        "deployment",
        "displayName",
        "dependsOn",
        "condition",
        "continueOnError",
        "timeoutInMinutes",
        "variables",
        "pool",
        "container",
        "strategy",
        "steps",
        "environment",
    ],
    ignored: &[
        ("cancelTimeoutInMinutes", "aqui cancelar para na hora"),
        ("workspace", "cada build tem a sua pasta, que começa limpa"),
        ("uses", "o que o job alcança é o que os ajustes dele dão"),
    ],
    refused: &[
        ("services", "suba o contêiner de apoio num passo, com docker/compose"),
        ("templateContext", "só existe com extends"),
    ],
};

/// The keys of the root that belong to the job, in a file with only `steps`.
pub const OF_THE_JOB: &[&str] = &[
    "steps",
    "container",
    "strategy",
    "workspace",
    "services",
    "timeoutInMinutes",
    "cancelTimeoutInMinutes",
    "continueOnError",
];

/// Gives `names` the variable `name`, and leaves in `texts` the ones that are no secret.
pub fn give(names: &mut Names, texts: &mut Vec<(String, String)>, name: &str, source: Source) {
    let key = variable_name(name);
    texts.retain(|(known, _)| *known != key);
    match source {
        Source::Credential(credential) => names.give(name, Known::Secret(credential)),
        Source::Text(value) => {
            names.give(name, Known::Text(value.clone()));
            texts.push((key, value));
        }
    }
}

/// Reads the `variables` of `node` over what `names` and `texts` have.
pub fn variables(shared: &mut Shared<'_>, node: &Node, names: &mut Names, texts: &mut Vec<(String, String)>) {
    let settings = shared.settings;
    for item in node.get("variables").and_then(Node::list).unwrap_or_default() {
        if let Some(group) = text(item, "group") {
            match settings.groups.get(group) {
                Some(values) => {
                    for (name, source) in values {
                        give(names, texts, name, source.clone());
                    }
                }
                None => refuse(
                    shared,
                    &item.at,
                    "group",
                    format!(
                        "o grupo {group} não tem valores aqui: diga cada um em azure.grupos, nos ajustes do job"
                    ),
                ),
            }
            continue;
        }
        let Some(name) = text(item, "name") else {
            refuse(shared, &item.at, "variables", "uma variável tem name e value, ou então um group");
            continue;
        };
        if OF_THE_BUILD.contains(&variable_name(name).as_str()) {
            refuse(shared, &item.at, name, "este nome é do build, e aqui ninguém o troca");
            continue;
        }
        let value = item.get("value").and_then(Node::text).unwrap_or_default();
        let running = value.trim().strip_prefix("$[").and_then(|value| value.strip_suffix(']'));
        match running.map_or_else(|| Ok(value.to_owned()), |expression| worth(expression.trim(), names)) {
            Ok(value) => give(names, texts, name, Source::Text(value)),
            Err(why) => refuse(shared, &item.at, name, why),
        }
    }
}

/// The agent the first of `asked` that says something wants.
fn pool(shared: &Shared<'_>, asked: [Option<&Entry>; 3], names: &Names) -> Result<Pool, (At, String)> {
    let found = asked.into_iter().flatten().find(|entry| !entry.value.is_empty());
    let Some(entry) = found else { return agent(shared, &At::default(), USUAL_IMAGE) };
    let decided = |at: &At, text: &str| names.decided(text).map_err(|why| (at.clone(), why));
    match &entry.value.kind {
        Kind::Scalar { text, .. } if text == "server" => {
            Err((entry.at.clone(), "é um job do servidor do Azure, sem agente".to_owned()))
        }
        Kind::Scalar { text, .. } => agent(shared, &entry.at, &decided(&entry.at, text)?),
        Kind::Map(fields) => {
            let (mut image, mut name) = (None, None);
            for field in fields.iter().filter(|field| !field.value.is_empty()) {
                let value = field.value.text().map(|text| decided(&field.at, text)).transpose()?;
                match (field.key.as_str(), value) {
                    ("vmImage", Some(value)) => image = Some((field.at.clone(), value)),
                    ("name", Some(value)) => name = Some((field.at.clone(), value)),
                    ("demands", _) => {
                        let why = "aqui um agente se escolhe pelo rótulo: diga a piscina em azure.imagens";
                        return Err((field.at.clone(), why.to_owned()));
                    }
                    (key, _) => {
                        return Err((field.at.clone(), format!("não sei o que {key} pede do agente")));
                    }
                }
            }
            // The pool of Azure itself has the images; another one is its own answer.
            let name = name.filter(|(_, name)| {
                !name.eq_ignore_ascii_case("Azure Pipelines") || shared.settings.label(name).is_some()
            });
            match name.or(image) {
                Some((at, asked)) => agent(shared, &at, &asked),
                None => agent(shared, &entry.at, USUAL_IMAGE),
            }
        }
        Kind::List(_) => Err((entry.at.clone(), "é um nome, ou um mapa com vmImage ou name".to_owned())),
    }
}

/// The agent that answers for the image or the pool `asked`.
fn agent(shared: &Shared<'_>, at: &At, asked: &str) -> Result<Pool, (At, String)> {
    let label = match shared.settings.label(asked) {
        Some(label) => Some(label).filter(|label| *label != "any"),
        None if asked.eq_ignore_ascii_case("Default") => None,
        None => {
            let why = format!(
                "não sei que agente faz o papel de {asked}: diga o rótulo em azure.imagens, nos ajustes do job"
            );
            return Err((at.clone(), why));
        }
    };
    let image = asked.to_lowercase().starts_with("windows");
    let windows = match label {
        Some("windows") => true,
        None | Some("linux" | "macos") => false,
        Some(_) => image,
    };
    Ok(Pool { at: at.clone(), asked: asked.to_owned(), label: label.map(str::to_owned), windows })
}

/// What `node` waits for, by position in `ids`.
fn depends(shared: &mut Shared<'_>, node: &Node, ids: &[String], what: &str) -> Option<Vec<usize>> {
    let entry = entry(node, "dependsOn")?;
    let written: Vec<(At, String)> = match &entry.value.kind {
        Kind::Scalar { text, .. } => vec![(entry.value.at.clone(), text.trim().to_owned())],
        Kind::List(items) => {
            items.iter().filter_map(|item| Some((item.at.clone(), item.text()?.trim().to_owned()))).collect()
        }
        Kind::Map(_) => {
            refuse(shared, &entry.at, "dependsOn", "é um nome, ou uma lista de nomes");
            Vec::new()
        }
    };
    let mut needs = Vec::new();
    for (at, name) in written.into_iter().filter(|(_, name)| !name.is_empty()) {
        match ids.iter().position(|id| !id.is_empty() && id.eq_ignore_ascii_case(&name)) {
            Some(at) if needs.contains(&at) => {}
            Some(at) => needs.push(at),
            None => refuse(shared, &at, "dependsOn", format!("não há {what} com o nome {name}")),
        }
    }
    Some(needs)
}

/// The positions in an order where each comes after what it needs, and else as in the file; or the
/// ones that wait for each other, the first one again at the end.
fn ordered(needs: &[Vec<usize>]) -> Result<Vec<usize>, Vec<usize>> {
    let mut order: Vec<usize> = Vec::new();
    while order.len() < needs.len() {
        let next = (0..needs.len()).find(|at| {
            !order.contains(at)
                && needs.get(*at).is_some_and(|needs| needs.iter().all(|need| order.contains(need)))
        });
        if let Some(next) = next {
            order.push(next);
            continue;
        }
        // Whoever is left waits for someone who is left too: going from one to the next comes back.
        let waits = |at: usize| {
            needs.get(at).and_then(|needs| needs.iter().find(|need| !order.contains(need))).copied()
        };
        let mut path: Vec<usize> = (0..needs.len()).find(|at| !order.contains(at)).into_iter().collect();
        while let Some(next) = path.last().copied().and_then(waits) {
            if let Some(start) = path.iter().position(|seen| *seen == next) {
                path.push(next);
                return Err(path.split_off(start));
            }
            path.push(next);
        }
        return Err(path);
    }
    Ok(order)
}

/// `list` in the order of [`ordered`], with the needs of each pointing to the new places; nothing
/// when they go in circles.
fn in_order<T>(
    shared: &mut Shared<'_>,
    list: Vec<T>,
    ids: &[String],
    needs: fn(&mut T) -> &mut Vec<usize>,
    node: fn(&T) -> &Node,
) -> Vec<T> {
    let mut list = list;
    let all: Vec<Vec<usize>> = list.iter_mut().map(|one| needs(one).clone()).collect();
    match ordered(&all) {
        Ok(order) => {
            let mut places: Vec<Option<T>> = list.into_iter().map(Some).collect();
            let mut sorted: Vec<T> = order.iter().filter_map(|at| places.get_mut(*at)?.take()).collect();
            for one in &mut sorted {
                for need in needs(one).iter_mut() {
                    *need = order.iter().position(|at| at == need).unwrap_or_default();
                }
            }
            sorted
        }
        Err(circle) => {
            let names: Vec<&str> = circle.iter().filter_map(|at| ids.get(*at)).map(String::as_str).collect();
            if let Some(first) = circle.first().and_then(|at| list.get(*at)) {
                let node = node(first);
                let at = entry(node, "dependsOn").map_or(&node.at, |entry| &entry.at).clone();
                refuse(
                    shared,
                    &at,
                    "dependsOn",
                    format!("um espera o outro, em círculo: {}", names.join(" → ")),
                );
            }
            Vec::new()
        }
    }
}

/// How many stages, jobs and legs of a matrix a pipeline may have.
const MAX_JOBS: usize = 300;

/// Counts `more` of them; `false`, said once, when they are too many.
fn plans(shared: &mut Shared<'_>, more: usize, at: &At) -> bool {
    let before = shared.planned;
    shared.planned = before.saturating_add(more);
    if before <= MAX_JOBS && shared.planned > MAX_JOBS {
        let why = format!("tem até {MAX_JOBS} estágios, jobs e variações de matrix");
        refuse(shared, at, "o pipeline", why);
    }
    shared.planned <= MAX_JOBS
}

/// The names the file gives to its parts, refusing one that repeats.
fn ids(shared: &mut Shared<'_>, list: &[Node], keys: &[&str], what: &str) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for node in list {
        let id = keys.iter().find_map(|key| text(node, key)).unwrap_or_default().to_owned();
        if !id.is_empty() && ids.iter().any(|known| known.eq_ignore_ascii_case(&id)) {
            refuse(shared, &node.at, &id, format!("já há {what} com este nome"));
        }
        ids.push(id);
    }
    ids
}

/// The stages of `root`, whose variables are already in `names`.
pub fn stages(shared: &mut Shared<'_>, root: &Node, names: &Names) -> Vec<StagePlan> {
    let shapes: Vec<&Entry> = root
        .map()
        .unwrap_or_default()
        .iter()
        .filter(|entry| ["stages", "jobs", "steps"].contains(&entry.key.as_str()))
        .collect();
    let only = match shapes.as_slice() {
        [only] => *only,
        [] => {
            refuse(
                shared,
                &root.at,
                "o arquivo",
                "um pipeline tem stages, jobs ou steps, e aqui não há nenhum",
            );
            return Vec::new();
        }
        [_, second, ..] => {
            refuse(shared, &second.at, &second.key, "um pipeline tem só um entre stages, jobs e steps");
            return Vec::new();
        }
    };
    let root_pool = entry(root, "pool");
    let list = match only.key.as_str() {
        "stages" => only.value.list().map(<[Node]>::to_vec),
        "jobs" => Some(vec![Node::map_at(&only.at, vec![only.clone()])]),
        _ => {
            let fields = root
                .map()
                .unwrap_or_default()
                .iter()
                .filter(|entry| OF_THE_JOB.contains(&entry.key.as_str()));
            let job = Node::map_at(&only.at, fields.cloned().collect());
            let jobs = Entry {
                key: "jobs".to_owned(),
                at: only.at.clone(),
                value: Node { at: only.at.clone(), kind: Kind::List(vec![job]) },
            };
            Some(vec![Node::map_at(&only.at, vec![jobs])])
        }
    };
    let Some(list) = list.filter(|list| !list.is_empty()) else {
        refuse(shared, &only.at, &only.key, "é uma lista com pelo menos um item");
        return Vec::new();
    };
    if !plans(shared, list.len(), &only.at) {
        return Vec::new();
    }
    let ids = ids(shared, &list, &["stage"], "um estágio");
    let mut stages = Vec::new();
    for (at, node) in list.iter().enumerate() {
        if node.map().is_none() {
            refuse(shared, &node.at, "stages", format!("um estágio é um mapa, e aqui há {}", node.word()));
            continue;
        }
        STAGE.check(shared, node);
        // Without `dependsOn`, a stage waits for the one above it; a job waits for no one.
        let needs = depends(shared, node, &ids, "um estágio")
            .unwrap_or_else(|| at.checked_sub(1).into_iter().collect());
        let mut names = names.clone();
        let mut texts = Vec::new();
        variables(shared, node, &mut names, &mut texts);
        let id = ids.get(at).map_or("", String::as_str);
        let label = text(node, "displayName").map(|text| names.fill(text)).unwrap_or_else(|| match id {
            "" => format!("Estágio {}", at + 1),
            id => id.to_owned(),
        });
        let stage_id = if id.is_empty() { "__default" } else { id };
        let jobs = jobs(shared, node, root_pool, &names, &texts, (stage_id, &label));
        stages.push(StagePlan { label, node: node.clone(), needs, names, jobs });
    }
    if stages.len() < list.len() {
        // Something was refused, and the positions do not match any more.
        return Vec::new();
    }
    in_order(shared, stages, &ids, |stage| &mut stage.needs, |stage| &stage.node)
}

fn jobs(
    shared: &mut Shared<'_>,
    stage: &Node,
    root_pool: Option<&Entry>,
    names: &Names,
    texts: &[(String, String)],
    (stage_id, stage_label): (&str, &str),
) -> Vec<JobPlan> {
    let Some(list) = stage.get("jobs").and_then(Node::list).filter(|list| !list.is_empty()) else {
        refuse(shared, &stage.at, stage_label, "um estágio tem jobs, uma lista com pelo menos um");
        return Vec::new();
    };
    if !plans(shared, list.len(), &stage.at) {
        return Vec::new();
    }
    let ids = ids(shared, list, &["job", "deployment"], "um job");
    let mut jobs = Vec::new();
    for (at, node) in list.iter().enumerate() {
        if node.map().is_none() {
            refuse(shared, &node.at, "jobs", format!("um job é um mapa, e aqui há {}", node.word()));
            return Vec::new();
        }
        JOB.check(shared, node);
        let needs = depends(shared, node, &ids, "um job neste estágio").unwrap_or_default();
        let id = ids.get(at).map_or("", String::as_str);
        let display = text(node, "displayName");
        let named = display.is_some() || !id.is_empty();
        let label = match (display, id) {
            (Some(display), _) => names.fill(display),
            (None, "") if list.len() == 1 => "Job".to_owned(),
            (None, "") => format!("Job {}", at + 1),
            (None, id) => id.to_owned(),
        };
        let deployment = node.get("deployment").is_some();
        let legs = if deployment { vec![(None, Vec::new())] } else { legs(shared, node) };
        if !plans(shared, legs.len() - 1, &node.at) {
            return Vec::new();
        }
        let pools = [entry(node, "pool"), entry(stage, "pool"), root_pool];
        let job_id = if id.is_empty() { "Job" } else { id };
        let mut parts = Vec::new();
        let mut seen = names.clone();
        variables(shared, node, &mut seen, &mut texts.to_vec());
        for (leg, own_variables) in legs {
            let (mut names, mut texts) = (names.clone(), texts.to_vec());
            variables(shared, node, &mut names, &mut texts);
            for (name, value) in own_variables {
                give(&mut names, &mut texts, &name, Source::Text(value));
            }
            let whole = leg.as_ref().map_or_else(|| label.clone(), |leg| format!("{label} {leg}"));
            let own: Vec<(String, String)> = [
                ("System.StageName", stage_id),
                ("System.StageDisplayName", stage_label),
                ("System.JobName", leg.as_deref().unwrap_or(job_id)),
                ("System.PhaseName", job_id),
                ("System.JobDisplayName", whole.as_str()),
                ("Agent.JobName", whole.as_str()),
            ]
            .into_iter()
            .map(|(name, value)| {
                names.give(name, Known::Text(value.to_owned()));
                (variable_name(name), value.to_owned())
            })
            .collect();
            let pool = pool(shared, pools, &names);
            let (env, written): (Vec<_>, Vec<_>) = texts.into_iter().partition(|(name, _)| is_name(name));
            parts.push(Part { leg, names, env, written: written.into_iter().collect(), own, pool });
        }
        jobs.push(JobPlan { label, named, deployment, node: node.clone(), needs, names: seen, parts });
    }
    in_order(shared, jobs, &ids, |job| &mut job.needs, |job| &job.node)
}

/// One leg of a matrix: its name and its variables.
type Leg = (Option<String>, Vec<(String, String)>);

/// The legs of the matrix of `job`; a job with no matrix has one, with no name.
fn legs(shared: &mut Shared<'_>, job: &Node) -> Vec<Leg> {
    let whole = vec![(None, Vec::new())];
    let Some(strategy) = entry(job, "strategy") else { return whole };
    let mut legs = None;
    for field in strategy.value.map().unwrap_or_default() {
        match field.key.as_str() {
            "maxParallel" => {
                shared.notes.add(
                    NoteKind::Ignored,
                    &field.at,
                    "maxParallel",
                    "aqui um build faz um estágio de cada vez",
                );
            }
            "parallel" if field.value.text().is_some_and(|text| text.trim() == "1") => {}
            "matrix" => match field.value.map() {
                Some(entries) => {
                    let leg = |entry: &Entry| {
                        let variables = entry.value.map().unwrap_or_default().iter();
                        let variables = variables
                            .map(|one| (one.key.clone(), one.value.text().unwrap_or_default().to_owned()));
                        (Some(entry.key.clone()), variables.collect())
                    };
                    legs =
                        Some(entries.iter().map(leg).collect::<Vec<Leg>>()).filter(|legs| !legs.is_empty());
                }
                None => refuse(
                    shared,
                    &field.at,
                    "matrix",
                    "é feita enquanto o build roda, e aqui os estágios se sabem antes",
                ),
            },
            "parallel" => refuse(
                shared,
                &field.at,
                "parallel",
                "divide os testes entre cópias do job, e aqui não há isso",
            ),
            key => refuse(shared, &field.at, key, "só existe num deployment"),
        }
    }
    legs.unwrap_or(whole)
}

/// The names of `own`, for a job to know which ones it is asked for.
pub fn own_names(own: &[(String, String)]) -> BTreeSet<String> {
    own.iter().map(|(name, _)| name.clone()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_comes_after_what_it_needs_and_a_circle_is_told_whole() {
        assert_eq!(ordered(&[vec![2], vec![], vec![1]]), Ok(vec![1, 2, 0]));
        assert_eq!(ordered(&[vec![], vec![], vec![0]]), Ok(vec![0, 1, 2]));
        assert_eq!(ordered(&[vec![], vec![2], vec![1]]), Err(vec![1, 2, 1]));
        assert_eq!(ordered(&[vec![1], vec![1]]), Err(vec![1, 1]));
    }
}
