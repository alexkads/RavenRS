//! The machines of a template of several (#1215): which they are, listed or found in the tailnet by
//! their tag, how loaded each is, and on which one the next agent comes up.
//!
//! The server asks where an agent goes in its round of every second, so nothing here waits for a
//! machine: the answers come in a thread and stay in [`Fleets`], and a round with no fresh answer
//! says it is measuring.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use ravenrs_process::{End, ProcessError, Spec};
use rpw_core::machines::{IdleRule, Machine};
use rpw_plugin_api::{CiError, Host, HostCheck, HostView, Place};
use serde_json::{Map, Value};

use crate::ssh::{System, destination, key_file};

/// How long an answer serves to choose a machine by.
const FRESH: Duration = Duration::from_secs(10);
/// How often the machines are asked when no build waits for them, for `rpw machines`.
const LOOK_AGAIN: Duration = Duration::from_secs(60);
/// How long a machine that did not answer is left alone.
const BACKOFF: Duration = Duration::from_secs(5 * 60);
/// How long a machine, or `tailscale`, has to answer.
const ANSWER: Duration = Duration::from_secs(5);
/// How long what is known of the machines of a template nobody asks for stays.
const FORGET: Duration = Duration::from_secs(60 * 60);
/// When a thread that asks is taken for gone.
const LOST: Duration = Duration::from_secs(60);

const MEASURING: &str = "medindo a carga das máquinas da frota";
const AWAY: &str = "fora da tailnet";

/// The names a machine's own settings take, and the setting of the launcher each one is.
const OWN: [(&str, &str); 6] = [
    ("user", "usuario"),
    ("port", "porta"),
    ("system", "sistema"),
    ("program", "programa"),
    ("folder", "pasta"),
    ("key", "chave"),
];

/// A machine of a template: what it is called, and the settings that reach it and start the agent.
#[derive(Clone, Debug, PartialEq)]
struct Target {
    name: String,
    settings: Value,
}

/// Where a template's machines come from.
#[derive(Clone, Debug, PartialEq)]
enum Source {
    /// The template lists them.
    Listed(Vec<Target>),
    /// The machines of the tailnet with a tag, asked of `program`.
    Tailnet { tag: String, program: String },
}

fn wrong(why: impl Into<String>) -> CiError {
    CiError::settings("hosts", why)
}

fn object<'v>(settings: &'v Value, key: &'static str) -> Result<Option<&'v Map<String, Value>>, CiError> {
    match &settings[key] {
        Value::Null => Ok(None),
        Value::Object(map) => Ok(Some(map)),
        _ => Err(CiError::settings(key, format!("{key} é uma tabela, como {key} = {{ user = \"ci\" }}"))),
    }
}

/// The machine `name` at `address`, with what `layers` say of it, the last one winning, over what the
/// template says for every machine.
fn target(
    settings: &Value,
    name: &str,
    address: &str,
    layers: &[&Map<String, Value>],
) -> Result<Target, CiError> {
    let serves = |text: &str, more: &[char]| {
        !text.is_empty()
            && !text.starts_with('-')
            && text.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(&c))
    };
    if !serves(address, &['-', '_', '.', ':']) {
        return Err(wrong(format!("{address:?} não é o endereço de uma máquina")));
    }
    if name.len() > 40 || !serves(name, &['-', '_', '.']) {
        return Err(wrong(format!(
            "{name:?} não serve de nome de máquina: use até 40 letras, números, - _ e ., em name"
        )));
    }
    let mut own = settings.as_object().cloned().unwrap_or_default();
    for key in ["hosts", "defaults", "per_host"] {
        own.remove(key);
    }
    for (key, value) in layers.iter().flat_map(|layer| layer.iter()) {
        if matches!(key.as_str(), "name" | "host") {
            continue;
        }
        let Some((_, setting)) = OWN.iter().find(|(known, _)| known == key) else {
            let known: Vec<&str> = OWN.iter().map(|(known, _)| *known).collect();
            return Err(wrong(format!("a máquina {name} não tem {key}; há {}", known.join(", "))));
        };
        own.insert((*setting).to_owned(), value.clone());
    }
    own.insert("host".to_owned(), address.into());
    own.insert("machine".to_owned(), name.into());
    let settings = Value::Object(own);
    System::in_settings(&settings)?;
    Ok(Target { name: name.to_owned(), settings })
}

/// What a machine at `address` is called unless the template says: the first part of its name, or
/// its whole number.
fn short(address: &str) -> &str {
    if address.parse::<std::net::IpAddr>().is_ok() {
        return address;
    }
    address.split('.').next().unwrap_or(address)
}

impl Source {
    /// Where the machines of `settings` come from; `None` when they say one machine, with `host`.
    fn of(settings: &Value) -> Result<Option<Self>, CiError> {
        let (defaults, per_host) = (object(settings, "defaults")?, object(settings, "per_host")?);
        let hosts = match &settings["hosts"] {
            Value::Null => return Ok(None),
            _ if settings["host"].is_string() => {
                return Err(wrong("o modelo diz host ou hosts, não os dois"));
            }
            Value::Array(hosts) => hosts,
            Value::Object(map) => {
                let tailnet = map.get("tailscale").filter(|_| map.len() == 1);
                let tag = tailnet.and_then(|t| t["tag"].as_str()).filter(|tag| tag.len() > "tag:".len());
                let Some(tag) = tag.filter(|tag| tag.starts_with("tag:")) else {
                    return Err(wrong(
                        "a tailnet entra só por uma tag, como hosts = { tailscale = { tag = \"tag:rpw\" } }",
                    ));
                };
                let program = tailnet.and_then(|t| t["program"].as_str()).unwrap_or("tailscale");
                return Ok(Some(Self::Tailnet { tag: tag.to_owned(), program: program.to_owned() }));
            }
            _ => return Err(wrong("hosts é uma lista de máquinas, ou { tailscale = { tag = \"tag:…\" } }")),
        };
        let empty = Map::new();
        let mut targets: Vec<Target> = Vec::new();
        for host in hosts {
            let (address, own) = match host {
                Value::String(address) => (address.as_str(), &empty),
                Value::Object(own) => {
                    let address = own.get("host").and_then(Value::as_str);
                    (address.ok_or_else(|| wrong("uma das máquinas não diz host"))?, own)
                }
                _ => return Err(wrong("cada máquina é um nome ou { host = \"…\", user = \"…\" }")),
            };
            let name = own.get("name").and_then(Value::as_str).unwrap_or_else(|| short(address));
            if targets.iter().any(|target| target.name == name) {
                return Err(wrong(format!("há duas máquinas chamadas {name}; dê um name a uma delas")));
            }
            let layers = [defaults.unwrap_or(&empty), own, layer(per_host, name)?.unwrap_or(&empty)];
            targets.push(target(settings, name, address, &layers)?);
        }
        if targets.is_empty() {
            return Err(wrong("a lista de máquinas está vazia"));
        }
        let stray = per_host.and_then(|map| map.keys().find(|key| !targets.iter().any(|t| t.name == **key)));
        if let Some(stray) = stray {
            return Err(CiError::settings("per_host", format!("{stray} não está em hosts")));
        }
        Ok(Some(Self::Listed(targets)))
    }

    /// The machines there are now: the ones that may be reached, and the ones of the tailnet that are
    /// off it. The error says why there is none: no `tailscale`, none with the tag.
    fn machines(&self, settings: &Value) -> Result<(Vec<Target>, Vec<Target>), String> {
        let (tag, program) = match self {
            Self::Listed(targets) => return Ok((targets.clone(), Vec::new())),
            Self::Tailnet { tag, program } => (tag, program),
        };
        let peers = peers(&tailnet(program)?, tag)?;
        if peers.is_empty() {
            return Err(format!("nenhuma máquina da tailnet tem a tag {tag}"));
        }
        let empty = Map::new();
        let defaults = object(settings, "defaults").ok().flatten().unwrap_or(&empty);
        let per_host = object(settings, "per_host").ok().flatten();
        let (mut there, mut away) = (Vec::new(), Vec::new());
        for peer in peers {
            let name = short(&peer.address);
            let system = Map::from_iter([("system".to_owned(), Value::from(peer.system))]);
            let own = layer(per_host, name).map_err(|e| e.to_string())?.unwrap_or(&empty);
            let target = target(settings, name, &peer.address, &[&system, defaults, own])
                .map_err(|e| e.to_string())?;
            if peer.online { there.push(target) } else { away.push(target) }
        }
        Ok((there, away))
    }
}

/// What `per_host` says of the machine `name`.
fn layer<'v>(
    per_host: Option<&'v Map<String, Value>>,
    name: &str,
) -> Result<Option<&'v Map<String, Value>>, CiError> {
    match per_host.and_then(|map| map.get(name)) {
        None => Ok(None),
        Some(Value::Object(own)) => Ok(Some(own)),
        Some(_) => Err(CiError::settings("per_host", format!("per_host.{name} é uma tabela"))),
    }
}

/// Whether `settings` say machines an agent may come up on: what `rpw validar` and the saving of a
/// template ask.
pub(crate) fn check(settings: &Value) -> Result<(), CiError> {
    match Source::of(settings)? {
        Some(Source::Tailnet { program, .. }) if ravenrs_process::resolve(&program).is_none() => {
            Err(wrong(no_tailscale(&program)))
        }
        _ => Ok(()),
    }
}

/// What `tailscale status --json` wrote.
pub(crate) fn tailnet(program: &str) -> Result<String, String> {
    let Some(at) = ravenrs_process::resolve(program) else { return Err(no_tailscale(program)) };
    Ok(answer_of(Spec::new(at).args(["status", "--json"]), "tailscale")?.join("\n"))
}

fn no_tailscale(program: &str) -> String {
    format!(
        "o {program} não está no PATH deste servidor: instale a Tailscale nele, ou diga onde ele está em \
         hosts.tailscale.program"
    )
}

/// A machine of the tailnet with the tag asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Peer {
    /// Its MagicDNS name, whole.
    pub(crate) address: String,
    pub(crate) online: bool,
    pub(crate) system: &'static str,
    /// Its system, as people read it.
    pub(crate) os: String,
}

impl Peer {
    /// What it is called.
    pub(crate) fn name(&self) -> &str {
        short(&self.address)
    }
}

/// The machines with `tag` in what `tailscale status --json` wrote, by name. One without it is never
/// here, whatever else it is.
pub(crate) fn peers(status: &str, tag: &str) -> Result<Vec<Peer>, String> {
    let status: Value =
        serde_json::from_str(status).map_err(|e| format!("o tailscale respondeu o que não se lê: {e}"))?;
    match status["BackendState"].as_str() {
        None | Some("Running") => {}
        Some(state) => return Err(format!("a Tailscale deste servidor não está ligada ({state})")),
    }
    let tagged = |peer: &&Value| {
        peer["Tags"].as_array().is_some_and(|tags| tags.iter().any(|t| t.as_str() == Some(tag)))
    };
    let mut found: Vec<Peer> = status["Peer"]
        .as_object()
        .into_iter()
        .flat_map(Map::values)
        .filter(tagged)
        .filter_map(|peer| {
            let address = peer["DNSName"].as_str()?.trim_end_matches('.');
            (!address.is_empty()).then(|| Peer {
                address: address.to_owned(),
                online: peer["Online"].as_bool().unwrap_or(false),
                system: if peer["OS"].as_str() == Some("windows") { "windows" } else { "posix" },
                os: match peer["OS"].as_str().unwrap_or_default() {
                    "linux" => "Linux".to_owned(),
                    "macOS" | "darwin" => "macOS".to_owned(),
                    "windows" => "Windows".to_owned(),
                    other => other.to_owned(),
                },
            })
        })
        .collect();
    found.sort_by(|a, b| a.address.cmp(&b.address));
    Ok(found)
}

/// The command that says how loaded a machine is: its load, and its CPUs in the last line.
fn load_command(system: System) -> &'static str {
    match system {
        System::Posix => {
            "sh -c 'cat /proc/loadavg 2>/dev/null || sysctl -n vm.loadavg; getconf _NPROCESSORS_ONLN'"
        }
        System::Windows => {
            "powershell -NoProfile -Command \"(Get-CimInstance Win32_Processor | Measure-Object \
             LoadPercentage -Average).Average; (Get-CimInstance Win32_ComputerSystem).NumberOfLogicalProcessors\""
        }
    }
}

/// What the machine answered to [`load_command`].
fn read_load(system: System, lines: &[String]) -> Option<Machine> {
    let mut lines = lines.iter().map(|line| line.trim()).filter(|line| !line.is_empty());
    let first = lines.next()?;
    let cpus: u32 = lines.next_back()?.parse().ok().filter(|cpus| *cpus > 0)?;
    let machine = Machine { cpus: Some(cpus), ..Machine::default() };
    match system {
        System::Posix => {
            let (load1, load5) = ravenrs_metrics::parse_load_average(first)?;
            Some(Machine { load1: Some(load1), load5: Some(load5), ..machine })
        }
        System::Windows => {
            let used: f64 = first.replace(',', ".").parse().ok()?;
            Some(Machine { cpu_free_pct: Some((100.0 - used).clamp(0.0, 100.0)), ..machine })
        }
    }
}

/// Runs `spec` to its end, at most [`ANSWER`]; the error says why there is no answer, in words.
fn answer_of(spec: Spec, program: &str) -> Result<Vec<String>, String> {
    let output = spec.timeout(ANSWER).output().map_err(|e| match e {
        ProcessError::NotFound(_) => format!("o programa {program} não está no PATH deste servidor"),
        other => format!("o {program} não rodou: {other}"),
    })?;
    if output.end == End::Code(0) {
        return Ok(output.stdout);
    }
    let last = output.stderr.iter().rev().map(|line| line.trim()).find(|line| !line.is_empty());
    Err(match (output.end, last) {
        (End::TimedOut, _) => format!("não respondeu em {} s", ANSWER.as_secs()),
        (_, Some(line)) => format!("sem resposta: {line}"),
        (End::Code(code), None) => format!("sem resposta: o {program} saiu com {code}"),
        _ => format!("sem resposta: o {program} parou"),
    })
}

/// The load of the machine of `target`, asked over `ssh`.
fn ask(host: &dyn Host, target: &Target) -> Result<Machine, String> {
    let system = System::in_settings(&target.settings).map_err(|e| e.to_string())?;
    let lines = over_ssh(host, target, load_command(system))?;
    read_load(system, &lines).ok_or_else(|| "respondeu, mas não disse a carga".to_owned())
}

/// What `command` wrote on the machine of `target`.
fn over_ssh(host: &dyn Host, target: &Target, command: &str) -> Result<Vec<String>, String> {
    // Two templates may ask the same machine at once: each question has its own file of the key.
    static ASKED: AtomicU64 = AtomicU64::new(0);
    let words = |e: CiError| e.to_string();
    let key = match target.settings["chave"].as_str().filter(|key| !key.is_empty()) {
        Some(credential) => {
            let name = format!("carga-{}-{}", target.name, ASKED.fetch_add(1, Ordering::Relaxed));
            Some(key_file(host, credential, &name).map_err(words)?)
        }
        None => None,
    };
    let answer = destination(&target.settings, key.as_ref().map(|k| k.display().to_string()).as_deref())
        .map_err(words)
        .and_then(|args| {
            let ssh = target.settings["ssh"].as_str().filter(|ssh| !ssh.is_empty()).unwrap_or("ssh");
            answer_of(Spec::new(ssh).args(args).arg(command), ssh)
        });
    if let Some(key) = key {
        let _ = std::fs::remove_file(key);
    }
    answer
}

/// Goes to the machine of `target` and tries what an agent there needs: `ssh`, its program, and the
/// way back to `server`.
fn try_one(host: &dyn Host, target: &Target, server: &str) -> HostCheck {
    let mut found = HostCheck { name: target.name.clone(), ..HostCheck::default() };
    let system = match System::in_settings(&target.settings) {
        Ok(system) => system,
        Err(e) => return HostCheck { why: Some(e.to_string()), ..found },
    };
    let program = target.settings["programa"].as_str().filter(|p| !p.is_empty()).unwrap_or(system.program());
    let agent = |words: &[&str]| {
        let line: Vec<String> =
            std::iter::once(&program).chain(words).map(|word| system.quote(word)).collect();
        over_ssh(host, target, &line.join(" "))
    };
    // The load first: it tells a machine that is not reached from one with no agent.
    if let Err(why) = over_ssh(host, target, load_command(system)) {
        return HostCheck { why: Some(why), ..found };
    }
    found.reached = true;
    let version = match agent(&["--versao"]) {
        Ok(lines) => lines.iter().find_map(|line| line.trim().strip_prefix("rpw-agent ").map(str::to_owned)),
        Err(why) => {
            return HostCheck { why: Some(format!("o {program} não roda lá ({why})")), ..found };
        }
    };
    if version.is_none() {
        return HostCheck { why: Some(format!("o {program} de lá não disse a versão")), ..found };
    }
    found.version = version;
    match agent(&["--check-server", server]) {
        Ok(_) => found.reaches_server = Some(true),
        Err(why) => {
            found.reaches_server = Some(false);
            found.why = Some(format!("de lá não se chega a {server} ({why})"));
        }
    }
    found
}

/// Each machine of the template with `settings`, tried at once ([`try_one`]); the machine of a
/// template of one too.
pub(crate) fn probe(host: &dyn Host, settings: &Value, server: &str) -> Result<Vec<HostCheck>, CiError> {
    let (targets, away) = match Source::of(settings)? {
        Some(source) => source.machines(settings).map_err(wrong)?,
        None => {
            let address = settings["host"].as_str().filter(|host| !host.is_empty());
            let address = address.ok_or_else(|| CiError::settings("host", "o modelo diz a máquina"))?;
            (vec![Target { name: short(address).to_owned(), settings: settings.clone() }], Vec::new())
        }
    };
    let mut found: Vec<HostCheck> = std::thread::scope(|threads| {
        let tries: Vec<_> =
            targets.iter().map(|target| threads.spawn(move || try_one(host, target, server))).collect();
        tries.into_iter().filter_map(|thread| thread.join().ok()).collect()
    });
    found.extend(away.into_iter().map(|target| HostCheck {
        name: target.name,
        why: Some(AWAY.to_owned()),
        ..HostCheck::default()
    }));
    found.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(found)
}

/// A machine as it was last seen.
#[derive(Clone, Debug)]
struct Seen {
    target: Target,
    at: Instant,
    /// How loaded it is, or why it did not answer.
    answer: Result<Machine, String>,
    /// Until when it is left alone, after not answering.
    alone_until: Option<Instant>,
}

/// The machines of one template, as they were last seen.
#[derive(Debug, Default)]
struct Fleet {
    /// Since when a thread asks them.
    asking: Option<Instant>,
    /// When the last answers came.
    done: Option<Instant>,
    /// When the server last wanted them.
    wanted: Option<Instant>,
    seen: Vec<Seen>,
    /// Why there is no machine at all: no `tailscale`, none with the tag.
    none: Option<String>,
}

/// Asks every machine of `source`, at once; the ones left alone keep what is in `before`.
fn look(host: &dyn Host, settings: &Value, source: &Source, before: &[Seen]) -> Result<Vec<Seen>, String> {
    let now = Instant::now();
    let (targets, away) = source.machines(settings)?;
    let mut seen: Vec<Seen> = away
        .into_iter()
        .map(|target| Seen { target, at: now, answer: Err(AWAY.to_owned()), alone_until: None })
        .collect();
    let mut asked: Vec<Target> = Vec::new();
    for target in targets {
        let quiet = before
            .iter()
            .find(|seen| seen.target == target && seen.alone_until.is_some_and(|until| until > now));
        match quiet {
            Some(quiet) => seen.push(quiet.clone()),
            None => asked.push(target),
        }
    }
    std::thread::scope(|threads| {
        let answers: Vec<_> = asked
            .into_iter()
            .map(|target| {
                threads.spawn(move || {
                    let answer = ask(host, &target);
                    let at = Instant::now();
                    let alone_until = answer.is_err().then(|| at + BACKOFF);
                    Seen { target, at, answer, alone_until }
                })
            })
            .collect();
        seen.extend(answers.into_iter().filter_map(|thread| thread.join().ok()));
    });
    seen.sort_by(|a, b| a.target.name.cmp(&b.target.name));
    Ok(seen)
}

/// The least loaded machine of `seen` that is idle by `rule` and not in `taken`; the error says why
/// there is none, machine by machine.
fn idlest<'s>(seen: &'s [Seen], taken: &[String], rule: &IdleRule) -> Result<&'s Target, String> {
    let mut whys: Vec<String> = Vec::new();
    let mut best: Option<(f64, &Target)> = None;
    for one in seen.iter().filter(|one| !taken.contains(&one.target.name)) {
        let name = &one.target.name;
        let machine = match &one.answer {
            Ok(machine) => machine,
            Err(why) => {
                whys.push(format!("{name} {why}"));
                continue;
            }
        };
        if let Some(reason) = rule.why_busy(machine) {
            whys.push(format!("{name} {}", machine.busy_words(&reason)));
            continue;
        }
        let load = machine.load_per_cpu().unwrap_or(0.0);
        if best.is_none_or(|(least, _)| load < least) {
            best = Some((load, &one.target));
        }
    }
    match best {
        Some((_, target)) => Ok(target),
        None if whys.is_empty() => Err("não há outra máquina na frota".to_owned()),
        None => Err(whys.join(", ")),
    }
}

/// The machines of every template of several, as they were last seen.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fleets(Arc<Mutex<BTreeMap<String, Fleet>>>);

impl Fleets {
    fn known(&self) -> MutexGuard<'_, BTreeMap<String, Fleet>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Forgets every machine: the plugin was switched off.
    pub(crate) fn forget(&self) {
        self.known().clear();
    }

    /// Asks the machines of `settings` in a thread when the last answers are older than `age` and no
    /// other thread is at it.
    fn look_when_older(&self, age: Duration, host: &Arc<dyn Host>, settings: &Value, source: &Source) {
        let (key, now) = (settings.to_string(), Instant::now());
        let before = {
            let mut known = self.known();
            known.retain(|_, fleet| fleet.wanted.is_some_and(|at| now.duration_since(at) < FORGET));
            let fleet = known.entry(key.clone()).or_default();
            fleet.wanted = Some(now);
            let busy = fleet.asking.is_some_and(|since| now.duration_since(since) < LOST);
            if busy || fleet.done.is_some_and(|at| now.duration_since(at) < age) {
                return;
            }
            fleet.asking = Some(now);
            fleet.seen.clone()
        };
        let (fleets, host, settings, source) = (self.clone(), host.clone(), settings.clone(), source.clone());
        // Without the thread, the fleet is asked again once this question is taken for lost.
        let _ = std::thread::Builder::new().name("rpw-agent-remote-load".to_owned()).spawn(move || {
            let found = look(host.as_ref(), &settings, &source, &before);
            // Forgotten meanwhile: the plugin was switched off.
            let mut known = fleets.known();
            let Some(fleet) = known.get_mut(&key) else { return };
            (fleet.asking, fleet.done) = (None, Some(Instant::now()));
            (fleet.seen, fleet.none) = match found {
                Ok(seen) => (seen, None),
                Err(why) => (Vec::new(), Some(why)),
            };
        });
    }

    /// Where the next agent of the template with `settings` comes up, with the machines in `taken`
    /// having one already.
    pub(crate) fn place(&self, host: &Arc<dyn Host>, settings: &Value, taken: &[String]) -> Place {
        let source = match Source::of(settings) {
            Ok(Some(source)) => source,
            Ok(None) => return Place::Only,
            Err(e) => return Place::Wait { why: e.to_string() },
        };
        self.look_when_older(FRESH, host, settings, &source);
        let known = self.known();
        let Some((fleet, done)) =
            known.get(&settings.to_string()).and_then(|fleet| Some((fleet, fleet.done?)))
        else {
            return Place::Wait { why: MEASURING.to_owned() };
        };
        if let Some(why) = &fleet.none {
            return Place::Wait { why: why.clone() };
        }
        let rule = IdleRule::in_settings(settings).unwrap_or_default();
        match idlest(&fleet.seen, taken, &rule) {
            Ok(target) if done.elapsed() < FRESH => {
                Place::On { host: target.name.clone(), settings: target.settings.clone() }
            }
            // The answers are old: the new ones are on their way.
            Ok(_) => Place::Wait { why: MEASURING.to_owned() },
            Err(why) => Place::Wait { why },
        }
    }

    /// The machines of the template with `settings`, as they were last seen.
    pub(crate) fn views(&self, host: &Arc<dyn Host>, settings: &Value) -> Vec<HostView> {
        let Ok(Some(source)) = Source::of(settings) else { return Vec::new() };
        self.look_when_older(LOOK_AGAIN, host, settings, &source);
        let rule = IdleRule::in_settings(settings).unwrap_or_default();
        let ago = |at: Instant| u64::try_from(at.elapsed().as_millis()).unwrap_or(u64::MAX);
        let known = self.known();
        let fleet = known.get(&settings.to_string());
        match (fleet.and_then(|fleet| Some((fleet, fleet.done?))), source) {
            (Some((Fleet { none: Some(why), .. }, done)), source) => vec![HostView {
                name: match source {
                    Source::Tailnet { tag, .. } => tag,
                    Source::Listed(_) => "hosts".to_owned(),
                },
                why: Some(why.clone()),
                checked_ms_ago: Some(ago(done)),
                ..HostView::default()
            }],
            (Some((fleet, _)), _) => fleet.seen.iter().map(|seen| seen.view(&rule, ago(seen.at))).collect(),
            (None, Source::Listed(targets)) => targets
                .into_iter()
                .map(|target| HostView { name: target.name, ..HostView::default() })
                .collect(),
            (None, Source::Tailnet { .. }) => Vec::new(),
        }
    }
}

impl Seen {
    fn view(&self, rule: &IdleRule, checked_ms_ago: u64) -> HostView {
        let machine = self.answer.as_ref().ok();
        let cpus = machine.and_then(|machine| machine.cpus);
        HostView {
            name: self.target.name.clone(),
            online: machine.is_some(),
            why: match &self.answer {
                Ok(machine) => rule.why_busy(machine).map(|reason| machine.busy_words(&reason)),
                Err(why) => Some(why.clone()),
            },
            // Windows has no load average: what its CPUs do, in the same unit.
            load1: machine.and_then(|machine| {
                machine.load1.or_else(|| Some(machine.load_per_cpu()? * f64::from(machine.cpus?)))
            }),
            cpus,
            checked_ms_ago: Some(checked_ms_ago),
        }
    }
}

#[cfg(test)]
mod tests {
    use rpw_plugin_api::testing::FakeHost;
    use serde_json::json;

    use super::*;

    fn listed(settings: Value) -> Vec<Target> {
        match Source::of(&settings).expect("the machines") {
            Some(Source::Listed(targets)) => targets,
            other => panic!("{other:?}"),
        }
    }

    fn refused(settings: Value) -> String {
        check(&settings).expect_err("refused").to_string()
    }

    fn seen(name: &str, answer: Result<(f64, u32), &str>) -> Seen {
        Seen {
            target: Target { name: name.into(), settings: json!({ "host": name }) },
            at: Instant::now(),
            answer: answer
                .map(|(load1, cpus)| Machine { load1: Some(load1), cpus: Some(cpus), ..Machine::default() })
                .map_err(str::to_owned),
            alone_until: None,
        }
    }

    #[test]
    fn each_machine_has_its_own_settings_over_the_ones_for_all() {
        let targets = listed(json!({
            "hosts": ["mac-mini.local", "fedora", { "host": "10.0.0.9", "name": "win11", "system": "windows", "port": 2222 }],
            "defaults": { "user": "ci", "program": "/usr/bin/rpw-agent" },
            "per_host": { "mac-mini": { "user": "alguem", "folder": "/tmp/agente" } },
            "memoria": "8G",
        }));
        assert_eq!(
            targets.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
            ["mac-mini", "fedora", "win11"]
        );
        assert_eq!(
            targets[0].settings,
            json!({ "host": "mac-mini.local", "machine": "mac-mini", "usuario": "alguem",
                "programa": "/usr/bin/rpw-agent", "pasta": "/tmp/agente", "memoria": "8G" })
        );
        assert_eq!(targets[1].settings["usuario"], "ci");
        assert_eq!(
            targets[2].settings,
            json!({ "host": "10.0.0.9", "machine": "win11", "usuario": "ci", "porta": 2222, "sistema": "windows",
                "programa": "/usr/bin/rpw-agent", "memoria": "8G" })
        );
        let args = destination(&targets[2].settings, None).expect("the words");
        assert_eq!(args[5..], ["-p", "2222", "ci@10.0.0.9", "--"]);
    }

    #[test]
    fn machines_that_cannot_be_are_refused_saying_why() {
        assert_eq!(Source::of(&json!({ "host": "mac" })).expect("one machine"), None);
        for (settings, says) in [
            (json!({ "host": "mac", "hosts": ["mac"] }), "não os dois"),
            (json!({ "hosts": [] }), "vazia"),
            (json!({ "hosts": "mac" }), "lista de máquinas"),
            (json!({ "hosts": ["mac.local", "mac.casa"] }), "duas máquinas chamadas mac"),
            (json!({ "hosts": ["-oProxyCommand=x"] }), "endereço"),
            (json!({ "hosts": ["mac; rm"] }), "endereço"),
            (json!({ "hosts": ["fe80::1"] }), "em name"),
            (json!({ "hosts": [{ "name": "mac" }] }), "não diz host"),
            (json!({ "hosts": ["mac"], "defaults": { "usr": "ci" } }), "não tem usr; há user, port"),
            (json!({ "hosts": ["mac"], "defaults": { "system": "dos" } }), "dos não existe"),
            (json!({ "hosts": ["mac"], "per_host": { "fedora": {} } }), "fedora não está em hosts"),
            (json!({ "hosts": { "tailscale": true } }), "só por uma tag"),
            (json!({ "hosts": { "tailscale": { "tag": "" } } }), "só por uma tag"),
            (json!({ "hosts": { "tailscale": { "tag": "rpw" } } }), "só por uma tag"),
        ] {
            let why = refused(settings.clone());
            assert!(why.contains(says), "{settings}: {why}");
        }
    }

    #[test]
    fn with_no_tailscale_the_template_is_refused_and_the_fleet_says_so() {
        let settings =
            json!({ "hosts": { "tailscale": { "tag": "tag:rpw", "program": "tailscale-que-nao-ha" } } });
        assert!(refused(settings.clone()).contains("o tailscale-que-nao-ha não está no PATH deste servidor"));
        let source = Source::of(&settings).expect("the source").expect("several machines");
        let host = FakeHost::new("agent-remote", &[]);
        let why = look(&host, &settings, &source, &[]).expect_err("no tailscale");
        assert!(why.contains("não está no PATH"), "{why}");
    }

    #[test]
    fn only_the_machines_of_the_tailnet_with_the_tag_enter() {
        let status = json!({
            "BackendState": "Running",
            "Self": { "DNSName": "servidor.rede.ts.net.", "Online": true, "Tags": ["tag:rpw"] },
            "Peer": {
                "a": { "DNSName": "fedora.rede.ts.net.", "OS": "linux", "Online": true, "Tags": ["tag:casa", "tag:rpw"] },
                "b": { "DNSName": "producao.rede.ts.net.", "OS": "linux", "Online": true, "Tags": ["tag:prod"] },
                "c": { "DNSName": "celular.rede.ts.net.", "OS": "iOS", "Online": true },
                "d": { "DNSName": "win11.rede.ts.net.", "OS": "windows", "Online": false, "Tags": ["tag:rpw"] },
                "e": { "DNSName": "quase.rede.ts.net.", "OS": "linux", "Online": true, "Tags": ["tag:rpw2"] },
            }
        });
        let found = peers(&status.to_string(), "tag:rpw").expect("the peers");
        assert_eq!(
            found,
            [
                Peer {
                    address: "fedora.rede.ts.net".into(),
                    online: true,
                    system: "posix",
                    os: "Linux".into()
                },
                Peer {
                    address: "win11.rede.ts.net".into(),
                    online: false,
                    system: "windows",
                    os: "Windows".into()
                },
            ]
        );
        assert!(peers(r#"{ "BackendState": "NeedsLogin", "Peer": null }"#, "tag:rpw").is_err());
        assert!(peers(r#"{ "BackendState": "Running", "Peer": null }"#, "tag:rpw").expect("none").is_empty());
        assert!(peers("não é JSON", "tag:rpw").is_err());
    }

    #[test]
    fn the_load_of_each_system_is_read() {
        let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
        let linux = read_load(System::Posix, &lines("0.52 0.58 0.59 1/389 12345\n8\n")).expect("linux");
        assert_eq!((linux.load1, linux.load5, linux.cpus), (Some(0.52), Some(0.58), Some(8)));
        let mac = read_load(System::Posix, &lines("{ 56,10 40,20 30,00 }\n12\n")).expect("macOS");
        assert_eq!((mac.load1, mac.cpus), (Some(56.1), Some(12)));
        let windows = read_load(System::Windows, &lines("25\r\n16\r\n")).expect("windows");
        assert_eq!((windows.load1, windows.load_per_cpu(), windows.cpus), (None, Some(0.25), Some(16)));
        assert_eq!(read_load(System::Posix, &lines("0.52 0.58 0.59 1/389 12345")), None);
        assert_eq!(read_load(System::Posix, &lines("Bem-vindo\n8")), None);
    }

    #[test]
    fn the_least_loaded_idle_machine_is_chosen_and_the_others_say_why_not() {
        let rule = IdleRule::default();
        let fleet = [
            seen("fedora", Ok((1.6, 8))),
            seen("linux", Ok((0.4, 4))),
            seen("mac", Ok((55.2, 12))),
            seen("win11", Err("não respondeu em 5 s")),
        ];
        let name = |taken: &[&str]| {
            let taken: Vec<String> = taken.iter().map(|name| (*name).to_owned()).collect();
            idlest(&fleet, &taken, &rule).map(|target| target.name.clone())
        };
        assert_eq!(name(&[]).as_deref(), Ok("linux"));
        assert_eq!(name(&["linux"]).as_deref(), Ok("fedora"));
        assert_eq!(
            name(&["linux", "fedora"]),
            Err("mac carga 4,6/CPU, win11 não respondeu em 5 s".to_owned())
        );
        assert_eq!(
            name(&["linux", "fedora", "mac", "win11"]),
            Err("não há outra máquina na frota".to_owned())
        );
        assert_eq!(
            idlest(&fleet[2..], &[], &IdleRule::off()).map(|target| target.name.as_str()),
            Ok("mac"),
            "with no rule, a loaded machine serves"
        );
    }
}
