//! The dialogs of the machines (#1217, T8 and T9): "Adicionar máquina", by the tailnet, with a token or by
//! a template, and "Pausas marcadas". The page of the machines is the plugin `fleet`'s and opens them by
//! name; "Adicionar agente" of the queue opens the first one on the way of the token.

use std::cell::Cell;
use std::rc::Rc;

use ravenrs::prelude::*;
use serde_json::{Value as Json, json};

use super::{S, nada, said};
use crate::texto;

/// The way of the tailnet, in the order they show.
pub(super) const BY_TAILNET: usize = 0;
/// The way of the token.
pub(super) const BY_TOKEN: usize = 1;

/// Every how many seconds the dialog open is read again: an installation goes on, or a machine is awaited.
const AGAIN: f64 = 2.0;
/// The days, from Monday, as the plugin `fleet` writes them and as people read them.
const DAYS: [(&str, &str); 7] = [
    ("seg", "Segunda"),
    ("ter", "Terça"),
    ("qua", "Quarta"),
    ("qui", "Quinta"),
    ("sex", "Sexta"),
    ("sáb", "Sábado"),
    ("dom", "Domingo"),
];

/// What the dialogs keep.
#[derive(Debug, Default)]
pub(super) struct Estado {
    open: State<bool>,
    way: State<usize>,
    /// What went wrong in the dialog open.
    error: State<String>,
    read_at: Cell<f64>,
    /// `GET /api/ci/machines/new`.
    new: State<Json>,
    // With a token.
    name: State<String>,
    labels: State<String>,
    token: State<String>,
    system: State<usize>,
    /// The machine as it came in, once it did.
    came: State<Json>,
    // By a template.
    template: State<String>,
    source: State<usize>,
    hosts: State<String>,
    user: State<String>,
    template_labels: State<String>,
    most: State<String>,
    max_load: State<String>,
    min_memory: State<String>,
    /// What each machine of the template answered.
    checked: State<Json>,
    checking: State<bool>,
    // The pauses.
    schedule_open: State<bool>,
    schedule: State<Json>,
    new_machine: State<usize>,
    new_days: [State<bool>; 7],
    new_from: State<String>,
    new_to: State<String>,
    new_reason: State<String>,
}

/// Opens "Adicionar máquina" on `way`.
pub(super) fn open(s: &Rc<S>, way: usize) {
    let m = &s.maquinas;
    m.way.set(way);
    m.error.set(String::new());
    m.new.set(Json::Null);
    m.token.set(String::new());
    m.came.set(Json::Null);
    m.checked.set(Json::Null);
    if m.template.get().is_empty() {
        m.template.set("frota".to_owned());
        m.template_labels.set("frota".to_owned());
        m.most.set("2".to_owned());
        m.max_load.set("0,7".to_owned());
        m.min_memory.set("15%".to_owned());
    }
    m.open.set(true);
    look(s);
}

/// Opens "Pausas marcadas".
pub(super) fn open_schedule(s: &Rc<S>) {
    let m = &s.maquinas;
    m.error.set(String::new());
    m.schedule.set(Json::Null);
    if m.new_from.get().is_empty() {
        m.new_from.set("23:00".to_owned());
        m.new_to.set("07:00".to_owned());
    }
    m.schedule_open.set(true);
    read_schedule(s);
}

fn read_schedule(s: &Rc<S>) {
    s.read("/api/ci/fleet/schedule", |s, body| s.maquinas.schedule.set(body));
    s.read("/api/ci/machines", |s, body| s.maquinas.came.set(body));
}

/// Reads again what the dialog open waits for.
fn look(s: &Rc<S>) {
    let m = &s.maquinas;
    if m.way.get() == BY_TAILNET {
        s.read("/api/ci/machines/new", |s, body| s.maquinas.new.set(body));
    } else if !m.token.get().is_empty() && m.came.get().is_null() {
        let name = m.name.get().trim().to_owned();
        s.read("/api/ci/agents", move |s, body| {
            let came = body.as_array().into_iter().flatten().find(|a| a["name"] == name.as_str());
            if let Some(agent) = came.filter(|agent| agent["connected"] == true) {
                s.maquinas.came.set(agent.clone());
            }
        });
    }
}

/// The two dialogs, when one is open.
pub(super) fn dialogs(s: &Rc<S>) -> AnyView {
    if s.maquinas.schedule_open.get() {
        return schedule_dialog(s);
    }
    if !s.maquinas.open.get() {
        return nada();
    }
    Box::new(Adding(s.clone()))
}

/// "Adicionar máquina", that reads again while it is open.
struct Adding(Rc<S>);

impl View for Adding {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let s = &self.0;
        let now = cx.now();
        if now - s.maquinas.read_at.get() >= AGAIN {
            s.maquinas.read_at.set(now);
            look(s);
        }
        cx.wake_at(s.maquinas.read_at.get() + AGAIN);
        cx.child(&add_dialog(s))
    }
}

fn caption(text: impl Into<String>) -> Text {
    Text::new(text).style(TextStyle::Caption).foreground(Semantic::InkMuted)
}

fn add_dialog(s: &Rc<S>) -> AnyView {
    let m = &s.maquinas;
    let way = m.way.get();
    let (description, content, action): (&str, AnyView, Option<Button>) = match way {
        BY_TAILNET => {
            ("Ela entra como agente permanente, com o serviço instalado e ligado no boot.", tailnet(s), None)
        }
        BY_TOKEN => {
            let make = s.clone();
            let button = Button::new("Fazer o token").icon(IconName::Key).on_click(move || make_token(&make));
            (
                "Para uma máquina que o servidor não alcança: rode o comando nela.",
                by_token(s),
                m.token.get().is_empty().then_some(button),
            )
        }
        _ => {
            let save = s.clone();
            (
                "O servidor sobe o agente quando um build pede e o derruba quando fica à toa.",
                by_template(s),
                Some(
                    Button::new("Criar modelo")
                        .loading(m.checking.get())
                        .on_click(move || save_template(&save)),
                ),
            )
        }
    };
    let error = m.error.get();
    let wrong: AnyView =
        if error.is_empty() { nada() } else { Box::new(Alert::message(error).tone(Tone::Danger)) };
    let ways = SegmentedControl::new(m.way.binding(), ["Pela Tailscale", "Com um token", "Por um modelo"])
        .label("Como a máquina entra");
    let close = {
        let s = s.clone();
        move || s.maquinas.open.set(false)
    };
    let done = m.way.get() == BY_TOKEN && !m.came.get().is_null();
    let mut dialog = Dialog::new(m.open.binding(), "Adicionar máquina")
        .description(description)
        .width(640.0)
        // A click beside it would lose a token that shows once.
        .close_on_backdrop(m.token.get().is_empty())
        .content(VStack::new((ways, content, wrong)).spacing(16.0).align(Align::Stretch))
        .action(
            Button::new(if done { "Concluir" } else { "Fechar" })
                .style(ButtonStyle::Secondary)
                .on_click(close),
        );
    if let Some(action) = action {
        dialog = dialog.action(action);
    }
    Box::new(dialog)
}

/// The machines of the tailnet with the tag and no agent, each with "Instalar" and how it goes.
fn tailnet(s: &Rc<S>) -> AnyView {
    let new = s.maquinas.new.get();
    let machines: Vec<&Json> = new["machines"].as_array().into_iter().flatten().collect();
    let mut parts: Vec<AnyView> = Vec::new();
    for machine in &machines {
        let name = machine["name"].as_str().unwrap_or_default().to_owned();
        let install = &machine["install"];
        let state = install["state"].as_str();
        let mut row = ListItem::new(name.clone())
            .icon(if machine["system"] == "Linux" { IconName::Server } else { IconName::Monitor })
            .subtitle(machine["system"].as_str().unwrap_or_default().to_owned());
        row = match (state, machine["online"] == true) {
            (Some("running"), _) => row.trailing("Instalando o agente…"),
            (Some("done"), _) => row.trailing("Esperando o primeiro oi…"),
            (_, false) => row.trailing("Desligada"),
            (failed, true) => {
                let (s, name) = (s.clone(), name.clone());
                let label = if failed.is_some() { "Tentar de novo" } else { "Instalar" };
                row.action(
                    Button::new(label)
                        .accessible_name(format!("{label} em {name}"))
                        .icon(IconName::Download)
                        .style(ButtonStyle::Secondary)
                        .size(ButtonSize::Small)
                        .on_click(move || {
                            s.send("/api/ci/machines/new", &json!({ "name": name }), |s, status, body| {
                                let wrong = if status == 200 { String::new() } else { said(&body) };
                                s.maquinas.error.set(wrong);
                                look(s);
                            });
                        }),
                )
            }
        };
        parts.push(Box::new(row));
        let lines: Vec<&str> =
            install["lines"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
        if !lines.is_empty() {
            parts.push(Box::new(CodeBlock::new(lines.join("\n"))));
        }
    }
    if new.is_null() {
        parts.push(Box::new(Text::new("Procurando na Tailscale…").foreground(Semantic::InkMuted)));
    } else if let Some(why) = new["why"].as_str() {
        parts.push(Box::new(
            Alert::new(
                "Não dá para procurar na Tailscale",
                format!("{why}. Os outros dois caminhos seguem."),
            )
            .tone(Tone::Warning),
        ));
    } else if machines.is_empty() {
        parts.push(Box::new(Text::new("Nenhuma máquina nova com a tag.").foreground(Semantic::InkMuted)));
    }
    parts.push(Box::new(Alert::new(
        "Só aparecem as máquinas com a tag tag:rpw",
        "A tag é posta no painel da Tailscale. As que já são agentes não entram na lista.",
    )));
    Box::new(VStack::new(parts).spacing(12.0).align(Align::Stretch))
}

fn make_token(s: &Rc<S>) {
    let m = &s.maquinas;
    let labels: Vec<String> =
        m.labels.get().split(',').map(|label| label.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    let body = json!({ "name": m.name.get().trim(), "labels": labels, "executors": 1 });
    s.send("/api/ci/agents/token", &body, |s, status, body| {
        if status == 200 {
            s.maquinas.error.set(String::new());
            s.maquinas.token.set(body["token"].as_str().unwrap_or_default().to_owned());
        } else {
            s.maquinas.error.set(said(&body));
        }
    });
}

fn by_token(s: &Rc<S>) -> AnyView {
    let m = &s.maquinas;
    let token = m.token.get();
    let name = m.name.get().trim().to_owned();
    if token.is_empty() {
        return Box::new(
            VStack::new((
                FormField::new(
                    "Nome",
                    TextField::new(m.name.binding()).placeholder("linux-1").autofocus().test_id("campo:Nome"),
                ),
                FormField::new(
                    "Rótulos a mais",
                    TextField::new(m.labels.binding())
                        .placeholder("gpu, estudio")
                        .test_id("campo:Rótulos a mais"),
                )
                .hint("Sistema e ferramentas ela descobre sozinha."),
            ))
            .spacing(12.0)
            .align(Align::Stretch),
        );
    }
    let labels: String = m.labels.get().split_whitespace().collect();
    let labels = if labels.is_empty() { String::new() } else { format!(" --rotulos {labels}") };
    let server = s.client.url_of("");
    let server = server.trim_end_matches('/');
    let words = format!("servico instalar --servidor {server} --nome {name}{labels}");
    let command = if m.system.get() == 0 {
        format!("RPW_AGENT_TOKEN={token} rpw-agent {words}")
    } else {
        format!("$env:RPW_AGENT_TOKEN = \"{token}\"; rpw-agent.exe {words}")
    };
    let came = m.came.get();
    let waits: AnyView = if came.is_null() {
        Box::new(
            HStack::new((Spinner::new(), Text::new(format!("Esperando {name} aparecer…"))))
                .spacing(8.0)
                .align(Align::Center),
        )
    } else {
        let able = &came["hello"]["capabilities"];
        let words: Vec<String> = [able["os"].as_str(), able["arch"].as_str()]
            .into_iter()
            .flatten()
            .map(str::to_owned)
            .chain(able["cpus"].as_u64().map(|cpus| format!("{cpus} núcleos")))
            .collect();
        Box::new(Alert::new(format!("{name} entrou"), words.join(", ")).tone(Tone::Success))
    };
    Box::new(
        VStack::new((
            HStack::new((
                Text::new("Na máquina nova, em até 10 minutos").font_weight(Weight::SEMIBOLD),
                Spacer::new(),
                SegmentedControl::new(m.system.binding(), ["macOS e Linux", "Windows"])
                    .label("Sistema da máquina"),
            ))
            .align(Align::Center),
            CodeBlock::new(command),
            caption(
                "O token vale uma vez, para esta máquina, e aparece só agora. O rpw-agent vem no mesmo pacote \
                 do rpw. Se a máquina não alcança este endereço, troque-o no comando.",
            ),
            waits,
        ))
        .spacing(12.0)
        .align(Align::Stretch),
    )
}

/// The template of machines reached by `ssh` the form says, or what is missing in it.
fn template_of(m: &Estado) -> Result<Json, String> {
    let parts = |text: String| -> Vec<String> {
        text.split([',', '\n']).map(|part| part.trim().to_owned()).filter(|part| !part.is_empty()).collect()
    };
    let name = m.template.get().trim().to_owned();
    if name.is_empty() {
        return Err("Dê um nome ao modelo.".to_owned());
    }
    let hosts = if m.source.get() == 1 {
        json!({ "tailscale": { "tag": "tag:rpw" } })
    } else {
        let hosts = parts(m.hosts.get());
        if hosts.is_empty() {
            return Err("Escreva ao menos uma máquina.".to_owned());
        }
        json!(hosts)
    };
    let mut settings = json!({ "hosts": hosts, "min_free_memory": m.min_memory.get().trim() });
    let load = m.max_load.get().trim().replace(',', ".");
    settings["max_load"] =
        load.parse::<f64>().map(|load| json!(load)).map_err(|_| "A carga por CPU é um número, como 0,7.")?;
    let user = m.user.get().trim().to_owned();
    if !user.is_empty() {
        settings["defaults"] = json!({ "user": user });
    }
    let most: u32 = m.most.get().trim().parse().map_err(|_| "O máximo ao mesmo tempo é um número.")?;
    Ok(json!({
        "name": name,
        "labels": parts(m.template_labels.get()),
        "launcher": "agent-remote",
        "settings": settings,
        "executors": 1,
        "max_agents": most.max(1),
    }))
}

fn save_template(s: &Rc<S>) {
    let template = match template_of(&s.maquinas) {
        Ok(template) => template,
        Err(why) => return s.maquinas.error.set(why),
    };
    let name = template["name"].clone();
    s.maquinas.checking.set(true);
    s.send("/api/ci/agents/templates", &template, move |s, status, body| {
        if status != 200 {
            s.maquinas.checking.set(false);
            return s.maquinas.error.set(said(&body));
        }
        s.maquinas.error.set(String::new());
        s.toasts.show("Modelo criado", "Testando cada máquina dele.", Tone::Success);
        s.load_occupancy();
        // One that does not answer stays in the template, and is left alone for some minutes.
        s.send("/api/ci/machines/check", &json!({}), move |s, status, body| {
            s.maquinas.checking.set(false);
            if status == 200 {
                let of = body.as_array().into_iter().flatten().filter(|check| check["template"] == name);
                s.maquinas.checked.set(of.cloned().collect());
            } else {
                s.maquinas.error.set(said(&body));
            }
        });
    });
}

fn by_template(s: &Rc<S>) -> AnyView {
    let m = &s.maquinas;
    let source: AnyView = if m.source.get() == 1 {
        Box::new(caption("A lista se atualiza sozinha quando você põe ou tira a tag tag:rpw."))
    } else {
        Box::new(
            FormField::new(
                "Máquinas",
                TextField::new(m.hosts.binding())
                    .placeholder("casa.local, mesa.local")
                    .test_id("campo:Máquinas"),
            )
            .hint("Os endereços, separados por vírgula. O servidor escolhe a menos carregada."),
        )
    };
    let field = |label: &str, value: &State<String>| {
        FormField::new(label, TextField::new(value.binding()).test_id(format!("campo:{label}")))
    };
    let checks: Vec<AnyView> = m
        .checked
        .get()
        .as_array()
        .into_iter()
        .flatten()
        .map(|check| -> AnyView {
            let ready = check["ready"] == true;
            let why = match (check["why"].as_str(), check["wanted_version"].as_str()) {
                (Some(why), _) => why.to_owned(),
                (None, Some(wanted)) => {
                    format!("O agente de lá não é o {wanted}: funciona, e convém atualizar.")
                }
                (None, None) => "Responde, e chega a este servidor.".to_owned(),
            };
            Box::new(
                ListItem::new(check["name"].as_str().unwrap_or_default().to_owned())
                    .icon(if ready { IconName::Check } else { IconName::TriangleAlert })
                    .tone(if ready { Tone::Success } else { Tone::Danger })
                    .subtitle(why),
            )
        })
        .collect();
    Box::new(
        VStack::new((
            Grid::new(2, (field("Nome do modelo", &m.template), field("Rótulos", &m.template_labels))),
            RadioGroup::new(
                m.source.binding(),
                ["Uma lista de máquinas", "As máquinas da Tailscale com tag:rpw"],
            )
            .label("De onde vêm as máquinas"),
            source,
            Grid::new(2, (field("Usuário do SSH", &m.user), field("Máximo ao mesmo tempo", &m.most))),
            Grid::new(
                2,
                (field("Carga por CPU até", &m.max_load), field("Memória livre de ao menos", &m.min_memory)),
            ),
            VStack::new(checks).align(Align::Stretch),
            caption(
                "Por SSH, com o plugin agent-remote. Modelos de Docker e de Kubernetes: rpw agentes modelo.",
            ),
        ))
        .spacing(12.0)
        .align(Align::Stretch),
    )
}

/// Keeps the pauses of `lines`.
fn save_schedule(s: &Rc<S>, lines: &[String], then: impl FnOnce(&Rc<S>) + 'static) {
    let body = json!({ "name": "fleet", "settings": { "schedule": lines.join("\n") } });
    s.send("/api/ci/plugins/settings", &body, move |s, status, body| {
        if status == 200 {
            s.maquinas.error.set(String::new());
            then(s);
        } else {
            s.maquinas.error.set(said(&body));
        }
        read_schedule(s);
    });
}

/// The line of the pause being made, as the plugin reads it.
fn new_line(m: &Estado, machines: &[String]) -> Result<String, String> {
    let machine = machines.get(m.new_machine.get()).ok_or("Escolha a máquina.")?;
    let days: Vec<&str> =
        DAYS.iter().zip(&m.new_days).filter(|(_, on)| on.get()).map(|((day, _), _)| *day).collect();
    let days =
        if days.is_empty() || days.len() == 7 { String::new() } else { format!(" {}", days.join(",")) };
    let reason = m.new_reason.get().trim().to_owned();
    if reason.is_empty() {
        return Err("Escreva o motivo: ele aparece para quem espera um build.".to_owned());
    }
    let (from, to) = (m.new_from.get(), m.new_to.get());
    Ok(format!("{machine} {}-{}{days} {reason}", from.trim(), to.trim()))
}

fn schedule_dialog(s: &Rc<S>) -> AnyView {
    let m = &s.maquinas;
    let kept = m.schedule.get();
    let lines: Vec<Json> = kept["lines"].as_array().cloned().unwrap_or_default();
    let texts: Rc<Vec<String>> =
        Rc::new(lines.iter().map(|line| line["text"].as_str().unwrap_or_default().to_owned()).collect());
    let mut rows: Vec<AnyView> = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        // A note somebody wrote among them stays as it is.
        let Some(machine) = line["machine"].as_str() else { continue };
        let when = line["when"].as_str().unwrap_or_default();
        let on = line["on"] == true;
        let next = line["next_ms"].as_i64().map(|next| format!("próxima às {}", texto::clock(next)));
        let toggle = {
            let (s, texts) = (s.clone(), texts.clone());
            Binding::new(
                move || on,
                move |on: bool| {
                    let mut lines = texts.to_vec();
                    let plain = lines[at].trim_start_matches('#').trim().to_owned();
                    lines[at] = if on { plain } else { format!("# {plain}") };
                    save_schedule(&s, &lines, |_| {});
                },
            )
        };
        let remove = {
            let (s, texts) = (s.clone(), texts.clone());
            move || {
                let mut lines = texts.to_vec();
                lines.remove(at);
                save_schedule(&s, &lines, |_| {});
            }
        };
        rows.push(Box::new(
            HStack::new((
                Toggle::new(toggle).small().accessible_name(format!("Ligar a pausa de {machine}: {when}")),
                VStack::new((
                    Text::new(format!("{machine} · {when}")).font_weight(Weight::SEMIBOLD),
                    caption(
                        [line["reason"].as_str().map(str::to_owned), next]
                            .into_iter()
                            .flatten()
                            .collect::<Vec<_>>()
                            .join(" · "),
                    ),
                ))
                .spacing(2.0)
                .align(Align::Stretch)
                .grow(1.0),
                IconButton::new(IconName::Trash2)
                    .label(format!("Apagar a pausa de {machine}"))
                    .on_click(remove),
            ))
            .spacing(12.0)
            .align(Align::Center),
        ));
    }
    if rows.is_empty() {
        rows.push(Box::new(Text::new("Nenhuma pausa marcada ainda.").foreground(Semantic::InkMuted)));
    }
    let machines: Vec<String> = m
        .came
        .get()
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|machine| machine["name"].as_str().map(str::to_owned))
        .collect();
    let days: Vec<AnyView> = DAYS
        .iter()
        .zip(&m.new_days)
        .map(|((_, day), on)| -> AnyView { Box::new(Checkbox::new(*day, on.binding())) })
        .collect();
    let add = {
        let (s, machines, texts) = (s.clone(), machines.clone(), texts.clone());
        move || match new_line(&s.maquinas, &machines) {
            Ok(line) => {
                let mut lines = texts.to_vec();
                lines.push(line);
                save_schedule(&s, &lines, |s| s.maquinas.new_reason.set(String::new()));
            }
            Err(why) => s.maquinas.error.set(why),
        }
    };
    let error = m.error.get();
    let wrong: AnyView =
        if error.is_empty() { nada() } else { Box::new(Alert::message(error).tone(Tone::Danger)) };
    let field = |label: &str, value: &State<String>| {
        FormField::new(label, TextField::new(value.binding()).test_id(format!("campo:{label}")))
    };
    let new = Card::new(
        VStack::new((
            Text::new("Nova pausa marcada").style(TextStyle::Headline),
            FormField::new(
                "Máquina",
                Select::new(m.new_machine.binding(), machines).label("Máquina da pausa").fill(),
            ),
            // Not a `FormField`: each day has its own name.
            Label::new("Dias"),
            Grid::new(4, days).spacing(8.0),
            caption("Nenhum marcado é todo dia."),
            Grid::new(2, (field("Das", &m.new_from), field("Até", &m.new_to))),
            field("Motivo", &m.new_reason),
            HStack::new((
                caption("Na hora do servidor. Pausa feita na mão vence a marcada."),
                Spacer::new(),
                Button::new("Marcar").size(ButtonSize::Small).on_click(add),
            ))
            .align(Align::Center),
        ))
        .spacing(12.0)
        .align(Align::Stretch),
    )
    .padding(16.0);
    let close = {
        let s = s.clone();
        move || s.maquinas.schedule_open.set(false)
    };
    Box::new(
        Dialog::new(m.schedule_open.binding(), "Pausas marcadas")
            .description(
                "Horários em que uma máquina fica em manutenção e não recebe builds. O cartão avisa a próxima.",
            )
            .width(680.0)
            .content(
                VStack::new((VStack::new(rows).spacing(10.0).align(Align::Stretch), new, wrong))
                    .spacing(16.0)
                    .align(Align::Stretch),
            )
            .action(Button::new("Fechar").style(ButtonStyle::Secondary).on_click(close)),
    )
}
