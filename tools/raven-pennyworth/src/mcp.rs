//! `rpw mcp`: the MCP server for sessions of AI (#941), over standard input and output.
//!
//! # Its role
//!
//! A session of AI (Claude Code, Codex) that uses the CI through the command line reads the help,
//! puts the commands together and reads whole logs. Through MCP it calls tools that say what they
//! take and give back the little it needs: the summary of a build instead of its log, a build
//! asked for and waited for in one call, a pipeline checked before it is applied.
//!
//! # How it works
//!
//! - **The server** is `RPW_SERVIDOR`, else the service installed on this computer, else
//!   `http://127.0.0.1:8080`, and **the key**
//!   `RPW_TOKEN` or the one `rpw ia instalar --chave -` saved: the same as the remote
//!   commands ([`crate::remote`]), whose client every tool uses.
//! - **The tools** (see [`RpwServer`]): to read, `resumo_geral`, `build` (the summary of
//!   [`rpw_core::summary`]), `log` (only a step, or the lines after one, with a ceiling),
//!   `fila_e_agentes`, `historico`, and of the fleet (#1215) `machines`, `machine` (one, with its
//!   last hour), `overview` (what runs on each machine, what waits and why, and the other servers
//!   this one reads) and `placement` (where a build goes or went, and why, #1216); to act, `rodar` (with `esperar`, which answers the summary
//!   at the end), `cancelar` and `repetir`; for pipelines, with no server, `validar_pipeline`,
//!   `converter_jenkinsfile`, `converter_azure_pipelines` and `esquema_pipeline`; and `evidencia`,
//!   which downloads what a build kept, its log and its `resumo.md` to a folder.
//! - **Other servers** (#1370): the server passes readings on to each server of its
//!   `remote_servers`, with the key of a reader it keeps (`GET /api/ci/remote`). `resumo_geral`
//!   brings their jobs in `outros_servidores`, and `resumo_geral`, `build`, `log`, `historico` and
//!   `placement` take `servidor` to read one of them. Nothing acts on another server from here.
//! - **The role of the key decides**: when the server says it is of a reader, the tools that act
//!   are switched off, so they are neither listed nor run. The server refuses them anyway.
//! - **No secret leaves**: the log comes hidden by the server, and there is no tool of credentials.
//! - **A failure** is an answer with `{codigo, saida, mensagem}`, the codes of the command line.
//! - Each call runs the blocking HTTP on a thread of its own, so a long `rodar` with `esperar`
//!   does not stop the server answering.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use rpw_plugin_api::CiError;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::cliente::Server;
use crate::saida::Refused;

/// The tools that act on builds: off for a key of a reader.
pub const ACTING: [&str; 8] =
    ["rodar", "cancelar", "repetir", "explicar", "pause", "resume", "off", "maintenance"];
/// The most lines `log` gives in one answer.
const MOST_LINES: usize = 400;
/// How long `rodar` with `esperar` waits unless told: half an hour.
const WAIT_S: u64 = 30 * 60;

const INSTRUCTIONS: &str = "Raven Pennyworth, o servidor de CI/CD. Para saber por que um build falhou, use build (o resumo: \
o passo que falhou com as últimas linhas, os testes quebrados e os diagnósticos do cargo) e só abra log de um passo \
quando o resumo não bastar. Para rodar e esperar, use rodar com esperar = true: a resposta é o resumo do fim. Para esperar builds já pedidos, use esperar. Mande \
sempre o objetivo em rodar: para que serve aquele build, numa frase. Antes \
de aplicar um .rpw.toml, confira com validar_pipeline; esquema_pipeline diz cada campo. evidencia baixa os \
artefatos, o log e o resumo.md de um build para anexar a um PR. Para saber o que está rodando em todas as \
máquinas, use overview; os jobs dos outros servidores que este lê vêm em outros_servidores do resumo_geral, \
e build, log e historico os leem com servidor. Para saber por que um build espera, veja o motivo de espera (waiting em build, why na fila \
do overview). machines diz a carga de cada máquina e machine a última hora de uma.";

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
struct Nothing {}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
struct OverviewOf {
    /// Só os jobs deste outro servidor (o name de servers no overview). Sem ele: os deste servidor e,
    /// em outros_servidores, os de cada servidor que este lê.
    servidor: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct BuildOf {
    /// O job, pelo caminho: apps/site, repo/main.
    job: String,
    /// O número do build; o último, quando não dito.
    numero: Option<u64>,
    /// Outro servidor que este lê (o name de servers no overview), para ler os jobs dele por este;
    /// este servidor quando não dito.
    servidor: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct LogOf {
    /// O job.
    job: String,
    /// O número do build.
    numero: u64,
    /// Só as linhas deste passo, pelo nó (o campo failed.step do resumo); todas quando não dito.
    passo: Option<String>,
    /// Só as linhas depois desta (o next_after da resposta anterior), para seguir um build.
    depois: Option<u64>,
    /// Quantas das últimas linhas, até 400; 100 quando não dito.
    limite: Option<usize>,
    /// Outro servidor que este lê (o name de servers no overview), para ler os jobs dele por este;
    /// este servidor quando não dito.
    servidor: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct MachineOf {
    /// O nome da máquina, como machines diz.
    name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct PauseOf {
    /// O nome da máquina, como machines diz.
    name: String,
    /// Por quantos minutos; até 10080 (7 dias).
    minutes: u64,
    /// Para quê, em poucas palavras ("atualizando o sistema"): quem espera um build lê isto.
    reason: Option<String>,
    /// Cancela o que roda nela e pede de novo, do começo, para ir a outra máquina. Sem isto, o que roda
    /// continua até acabar.
    cancel_running: Option<bool>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct StopOf {
    /// O nome da máquina, como machines diz.
    name: String,
    /// Para quê, em poucas palavras.
    reason: Option<String>,
    /// Cancela o que roda nela e pede de novo, do começo, para ir a outra máquina.
    cancel_running: Option<bool>,
}

#[derive(Debug, Default, Deserialize, schemars::JsonSchema)]
struct HistoryOf {
    /// Quantos builds, os mais novos primeiro; 20 quando não dito.
    limite: Option<u64>,
    /// Outro servidor que este lê (o name de servers no overview), para ler os jobs dele por este;
    /// este servidor quando não dito.
    servidor: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct RunOf {
    /// O job.
    job: String,
    /// Os valores dos parâmetros, pelo nome.
    parametros: Option<Map<String, Value>>,
    /// Recomendado: para que serve este build, em uma frase de até 200 caracteres ("confere a
    /// correção do login"). O painel, o status e o resumo mostram; sem ele, vale o objetivo do job.
    objetivo: Option<String>,
    /// A única máquina onde ele pode rodar, pelo nome que machines diz. Sem ela, o servidor escolhe.
    on: Option<String>,
    /// Como escolher a máquina, no lugar do que o job diz: fastest, local-first, spread ou stay.
    placement: Option<String>,
    /// A prioridade: 0 quando não dita. Maior sai antes da fila e, numa máquina que já roda builds de
    /// prioridade menor que cedem a CPU (yield = "yes"), entra ao lado deles sem esperar. Para um build
    /// curto e urgente.
    prioridade: Option<i32>,
    /// Espera o build acabar e responde o resumo dele.
    esperar: Option<bool>,
    /// Quanto esperar, em segundos; 1800 quando não dito.
    prazo_s: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct WaitOf {
    /// O job.
    job: String,
    /// Os números dos builds; sem nenhum, o mais recente do job.
    numeros: Option<Vec<u64>>,
    /// Quanto esperar, em segundos; 1800 quando não dito.
    prazo_s: Option<u64>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct ActOn {
    /// O job.
    job: String,
    /// O número do build.
    numero: u64,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct PipelineText {
    /// O texto do pipeline.
    texto: String,
    /// O nome do arquivo, que diz o formato: Jenkinsfile, azure-pipelines.yml, ou .rpw.toml quando não
    /// dito. Os templates de um azure-pipelines.yml são lidos do repositório em que ele está: mande o
    /// caminho inteiro.
    arquivo: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct JenkinsfileText {
    /// O texto do Jenkinsfile declarativo.
    texto: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct AzureFile {
    /// O caminho do azure-pipelines.yml nesta máquina; os templates são lidos do repositório dele.
    arquivo: String,
    /// A branch para a qual as condições são decididas; main quando não dita.
    branch: Option<String>,
    /// O que os ajustes do job dizem em azure: grupos, variaveis, registros, imagens e publicar.
    ajustes: Option<Value>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct EvidenceOf {
    /// O job.
    job: String,
    /// O número do build.
    numero: u64,
    /// A pasta onde gravar: os artefatos, log.txt e resumo.md.
    pasta: String,
    /// O PR (URL, ou número no repositório da pasta atual) que recebe o resumo.md como comentário,
    /// pelo gh deste computador. Só quando a pessoa pediu: o comentário é público no PR.
    pr: Option<String>,
}

/// The MCP server of Raven Pennyworth. See the [module](self).
pub struct RpwServer {
    router: ToolRouter<Self>,
}

fn answer(result: Result<Value, Refused>) -> CallToolResult {
    match result {
        Ok(value) => CallToolResult::structured(value),
        Err(refused) => CallToolResult::structured_error(refused.to_json()),
    }
}

/// What a conversion answers: the TOML and the notes, each with its line.
fn converted(conversion: &rpw_plugin_format_toml::convert::Conversion) -> CallToolResult {
    let notes: Vec<Value> = conversion
        .notes
        .iter()
        .map(|note| json!({ "linha": note.line, "o_que": note.what, "por_que": note.why, "nota": note.to_string() }))
        .collect();
    CallToolResult::structured(
        json!({ "toml": conversion.toml, "completo": conversion.complete(), "notas": notes }),
    )
}

/// Runs `work`, which speaks HTTP and may wait, on a thread of its own.
async fn blocking(work: impl FnOnce(&Server) -> Result<Value, Refused> + Send + 'static) -> CallToolResult {
    blocking_on(None, work).await
}

/// [`blocking`], reading the other server `via` through this one when it is said (#1370).
async fn blocking_on(
    via: Option<String>,
    work: impl FnOnce(&Server) -> Result<Value, Refused> + Send + 'static,
) -> CallToolResult {
    let done = tokio::task::spawn_blocking(move || work(&Server::new(None).through(via))).await;
    match done {
        Ok(result) => answer(result),
        Err(e) => CallToolResult::structured_error(Refused::local_json(e.to_string())),
    }
}

/// Takes a machine out of the queue until somebody puts it back: `off` or `maintenance`.
async fn stop(how: &'static str, input: StopOf) -> CallToolResult {
    let order = json!({ "reason": input.reason, "cancel_running": input.cancel_running.unwrap_or_default() });
    blocking(move |server| crate::machines::act(server, how, &input.name, &order)).await
}

/// The last build of `job`.
fn last(server: &Server, job: &str) -> Result<u64, Refused> {
    let builds = server.get("/api/ci/builds", &[("job", job.to_owned())])?;
    let newest =
        builds.as_array().and_then(|list| list.iter().filter_map(|b| b.get("number")?.as_u64()).max());
    newest.ok_or_else(|| Refused::local(format!("o job {job} ainda não tem build")))
}

/// The jobs of this server and, in `outros_servidores`, those of each server it reads (#1370): a
/// server that does not answer says why, and holds nothing back.
fn everything(server: &Server) -> Result<Value, Refused> {
    let mut said = crate::remote::overview(server)?;
    let fleet = server.get(rpw_core::fleet::FLEET_PATH, &[]).unwrap_or(Value::Null);
    let names: Vec<String> = fleet["servers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|other| other["name"].as_str().map(str::to_owned))
        .collect();
    if names.is_empty() {
        return Ok(said);
    }
    let others: Vec<Value> = names
        .into_iter()
        .map(|name| {
            let through = Server::new(None).through(Some(name.clone()));
            match crate::remote::overview(&through) {
                Ok(read) => json!({ "servidor": name, "jobs": read["jobs"], "queue": read["queue"] }),
                Err(refused) => json!({ "servidor": name, "erro": refused.to_json()["mensagem"] }),
            }
        })
        .collect();
    said["outros_servidores"] = json!(others);
    Ok(said)
}

fn summary(server: &Server, job: &str, number: u64) -> Result<Value, Refused> {
    server.get("/api/ci/build/summary", &[("job", job.to_owned()), ("number", number.to_string())])
}

#[tool_router]
impl RpwServer {
    /// The server with every tool, those that act off when `reader` (a key of the role Leitores).
    pub fn new(reader: bool) -> Self {
        let mut router = Self::tool_router();
        if reader {
            for name in ACTING {
                router.disable_route(name);
            }
        }
        Self { router }
    }

    #[tool(
        description = "Cada job com para que serve (description), o número, o estado e o objetivo do último build, e os builds na fila; em outros_servidores, o mesmo de cada servidor que este lê. Com servidor, só os daquele. Para ler um build de outro servidor, mande o mesmo servidor em build, log e historico.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn resumo_geral(&self, Parameters(input): Parameters<OverviewOf>) -> CallToolResult {
        match input.servidor.filter(|name| !name.trim().is_empty()) {
            Some(name) => blocking_on(Some(name), crate::remote::overview).await,
            None => blocking(everything).await,
        }
    }

    #[tool(
        name = "build",
        description = "O resumo de um build, feito para ler pouco: estado, objetivo, causa, commit, duração, o estágio e o passo que falharam com as últimas 30 linhas, os testes que falharam com a mensagem, os diagnósticos do cargo com arquivo e linha, o que o build guardou, em que máquina ele rodou e a carga dela no início, agora e no pico (machine), por que ele espera se está na fila (waiting), o que cada passo rodando faz agora (processos, CPU, memória, última linha, arquivos, e o aviso de parado) e o pico e a média de CPU e memória de cada passo. Menos de 8 KB.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn build_summary(&self, Parameters(input): Parameters<BuildOf>) -> CallToolResult {
        blocking_on(input.servidor.clone(), move |server| {
            let number = match input.numero {
                Some(number) => number,
                None => last(server, &input.job)?,
            };
            summary(server, &input.job, number)
        })
        .await
    }

    #[tool(
        description = "As linhas do log de um build, com os segredos escondidos: de um passo só (o failed.step do resumo), ou depois de uma linha, só as últimas (100, até 400), e a máquina onde ele rodou, com a carga. Use só quando o resumo de build não bastar.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn log(&self, Parameters(input): Parameters<LogOf>) -> CallToolResult {
        blocking_on(input.servidor.clone(), move |server| {
            let lines = server.log(&input.job, input.numero, input.depois.unwrap_or(0))?;
            let wanted: Vec<&Value> = lines
                .iter()
                .filter(|line| {
                    input.passo.as_ref().is_none_or(|step| line.get("step").and_then(Value::as_str) == Some(step))
                })
                .collect();
            let most = input.limite.unwrap_or(100).clamp(1, MOST_LINES);
            let from = wanted.len().saturating_sub(most);
            let next_after = lines.iter().filter_map(|l| l.get("seq")?.as_u64()).max();
            let kept: Vec<Value> = wanted[from..]
                .iter()
                .map(|line| json!({ "seq": line.get("seq"), "step": line.get("step"), "text": line.get("text") }))
                .collect();
            let mut said = json!({ "lines": kept, "omitted": from, "next_after": next_after });
            if let Some(machine) = server.build(&input.job, input.numero)?.pointer("/build/machine") {
                said["machine"] = machine.clone();
            }
            Ok(said)
        })
        .await
    }

    #[tool(
        description = "Os builds na fila, com o motivo de cada espera (não cabe, máquina ocupada, espera um executor), os agentes conectados com os rótulos e, onde há capacidade declarada, quanto de cada máquina os builds usam.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn fila_e_agentes(&self, Parameters(_): Parameters<Nothing>) -> CallToolResult {
        blocking(|server| {
            let queue = server.get("/api/ci/queue", &[])?;
            let agents = server.get("/api/ci/agents", &[])?;
            Ok(json!({ "queue": queue, "agents": agents, "capacity": crate::remote::capacity(server) }))
        })
        .await
    }

    #[tool(
        description = "As máquinas da frota: o host, se está no ar, a carga por CPU, as CPUs, a memória livre, os executores livres, a versão, os builds que ela roda (objetivo, etapa e o que faz agora) e se está ociosa ou por que não pega outro build.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn machines(&self, Parameters(_): Parameters<Nothing>) -> CallToolResult {
        blocking(|server| Ok(json!({ "machines": crate::machines::machines(server)? }))).await
    }

    #[tool(
        description = "Uma máquina da frota com a última hora dela: o mínimo, a média e o máximo da carga por CPU e da memória livre a cada 5 minutos, com quantos builds ela rodava.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn machine(&self, Parameters(input): Parameters<MachineOf>) -> CallToolResult {
        blocking(move |server| server.get("/api/ci/machine", &[("name", input.name)])).await
    }

    #[tool(
        description = "Para onde vai um build que espera, ou para onde foi o que já começou, e por quê: quando terminaria em cada máquina que pode rodá-lo, as descartadas com o motivo, quem decidiu, a sugestão de outra máquina e quantas vezes ele mudou.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn placement(&self, Parameters(input): Parameters<BuildOf>) -> CallToolResult {
        blocking_on(input.servidor.clone(), move |server| {
            let number = match input.numero {
                Some(number) => number,
                None => last(server, &input.job)?,
            };
            server.get("/api/ci/placement", &[("job", input.job), ("number", number.to_string())])
        })
        .await
    }

    #[tool(
        description = "Tudo de uma vez, para saber o que está rodando em todas as máquinas: cada máquina com os builds dela (objetivo, etapa, o que faz agora e a carga), os builds na fila com o motivo da espera, a máquina de cada um, em quanto tempo terminaria lá e a sugestão de outra (queue), e as máquinas e a fila dos outros servidores que este lê (servers). Uma máquina ou um servidor fora do ar aparece como sem resposta, com o último estado conhecido.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn overview(&self, Parameters(_): Parameters<Nothing>) -> CallToolResult {
        blocking(|server| server.get(rpw_core::fleet::FLEET_PATH, &[])).await
    }

    #[tool(
        description = "Os últimos builds de todos os jobs, os mais novos primeiro.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn historico(&self, Parameters(input): Parameters<HistoryOf>) -> CallToolResult {
        blocking_on(input.servidor.clone(), move |server| {
            let limit = input.limite.unwrap_or(20).clamp(1, 200);
            server.get("/api/ci/history", &[("limit", limit.to_string())])
        })
        .await
    }

    #[tool(
        description = "Pede um build de um job, com parâmetros, o objetivo (recomendado: para que serve este build, até 200 caracteres) e a prioridade (um build curto e urgente, com prioridade maior, entra ao lado de um longo que cede a CPU). Com esperar = true, espera ele acabar (até prazo_s) e responde o resumo do build; sem, responde o número.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn rodar(&self, Parameters(input): Parameters<RunOf>) -> CallToolResult {
        blocking(move |server| {
            let mut body = json!({ "job": input.job, "parameters": input.parametros.unwrap_or_default() });
            if let Some(objective) = &input.objetivo {
                body["objective"] = json!(objective);
            }
            if let Some(priority) = input.prioridade {
                body["priority"] = json!(priority);
            }
            for (field, value) in [("on", &input.on), ("placement", &input.placement)] {
                if let Some(value) = value {
                    body[field] = json!(value);
                }
            }
            let asked = server.post("/api/ci/run", &body)?;
            let number = asked.get("number").and_then(Value::as_u64).unwrap_or_default();
            if input.esperar != Some(true) {
                return Ok(asked);
            }
            let until = Instant::now() + Duration::from_secs(input.prazo_s.unwrap_or(WAIT_S));
            loop {
                let build = server.build(&input.job, number)?;
                let status = build.pointer("/build/status").and_then(Value::as_str).unwrap_or_default();
                if !matches!(status, "queued" | "running" | "") {
                    return summary(server, &input.job, number);
                }
                if Instant::now() > until {
                    return Ok(json!({ "job": input.job, "number": number, "status": status, "waited": "o prazo passou; o build segue: peça build depois" }));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .await
    }

    #[tool(
        description = "Espera builds já pedidos acabarem (os números, ou o mais recente do job), até prazo_s, sem seguir o log. Responde cada build com o estado e a saida (0 passou, 1 falhou, 7 instável), e a pior delas; com o prazo vencido, saida 8 e os que ainda rodam. Um servidor que cala é perguntado de novo por 30 s.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    async fn esperar(&self, Parameters(input): Parameters<WaitOf>) -> CallToolResult {
        blocking(move |server| {
            let numbers = match input.numeros.filter(|numbers| !numbers.is_empty()) {
                Some(numbers) => numbers,
                None => vec![last(server, &input.job)?],
            };
            let until = Instant::now() + Duration::from_secs(input.prazo_s.unwrap_or(WAIT_S));
            let mut quiet_since: Option<Instant> = None;
            loop {
                let mut builds = Vec::new();
                for number in &numbers {
                    match server.build(&input.job, *number) {
                        Ok(build) => {
                            quiet_since = None;
                            let status = build.pointer("/build/status").and_then(Value::as_str).unwrap_or_default();
                            builds.push(json!({ "job": input.job, "number": number, "status": status }));
                        }
                        Err(refused) if refused.exit() == crate::saida::Exit::Unreachable => {
                            let since = *quiet_since.get_or_insert_with(Instant::now);
                            if since.elapsed() >= Duration::from_secs(30) {
                                return Err(refused);
                            }
                            builds.push(json!({ "job": input.job, "number": number, "status": "" }));
                        }
                        Err(refused) => return Err(refused),
                    }
                }
                let ended = |b: &Value| !matches!(b["status"].as_str().unwrap_or_default(), "queued" | "running" | "");
                if builds.iter().all(ended) {
                    let codes: Vec<i32> = builds.iter().map(|b| crate::remote::exit_of(b["status"].as_str().unwrap_or_default())).collect();
                    for (build, code) in builds.iter_mut().zip(&codes) {
                        build["saida"] = json!(code);
                    }
                    let worst = [1, 7].into_iter().find(|code| codes.contains(code)).unwrap_or(0);
                    return Ok(json!({ "builds": builds, "saida": worst }));
                }
                if Instant::now() > until {
                    return Ok(json!({ "builds": builds, "saida": 8, "waited": "o prazo passou e há build rodando: peça esperar de novo" }));
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        })
        .await
    }

    #[tool(
        description = "Por que um build falhou, em duas ou três frases escritas por uma IA local (o plugin explain do servidor, que precisa estar ligado), guardadas com o build: a segunda vez não roda o modelo de novo.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn explicar(&self, Parameters(input): Parameters<BuildOf>) -> CallToolResult {
        // With another server, the POST is refused: through this one it is only read.
        blocking_on(input.servidor.clone(), move |server| {
            let number = match input.numero {
                Some(number) => number,
                None => last(server, &input.job)?,
            };
            // The local AI takes minutes on a busy machine: asked again until it is kept (#1370).
            crate::remote::explain_and_wait(server, &input.job, number)
        })
        .await
    }

    #[tool(
        description = "Cancela um build na fila ou rodando.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn cancelar(&self, Parameters(input): Parameters<ActOn>) -> CallToolResult {
        blocking(move |server| {
            server.post("/api/ci/cancel", &json!({ "job": input.job, "number": input.numero }))
        })
        .await
    }

    #[tool(
        description = "Roda de novo um build, com os mesmos parâmetros; responde o número do novo.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn repetir(&self, Parameters(input): Parameters<ActOn>) -> CallToolResult {
        blocking(move |server| {
            server.post("/api/ci/rebuild", &json!({ "job": input.job, "number": input.numero }))
        })
        .await
    }

    #[tool(
        description = "Pausa uma máquina por um tempo: ela não pega build novo e volta sozinha no fim do prazo. O que já roda nela continua. Só com uma chave de administrador, e só quando a pessoa pediu.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn pause(&self, Parameters(input): Parameters<PauseOf>) -> CallToolResult {
        let order = json!({
            "minutes": input.minutes,
            "reason": input.reason,
            "cancel_running": input.cancel_running.unwrap_or_default(),
        });
        blocking(move |server| crate::machines::act(server, "pause", &input.name, &order)).await
    }

    #[tool(
        description = "Desliga uma máquina da fila: ela não pega build novo até alguém usar resume. A máquina continua ligada. Só com uma chave de administrador, e só quando a pessoa pediu.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn off(&self, Parameters(input): Parameters<StopOf>) -> CallToolResult {
        stop("off", input).await
    }

    #[tool(
        description = "Põe uma máquina em manutenção: ela não pega build novo até alguém usar resume, e quem vê a frota sabe que estão mexendo nela. Só com uma chave de administrador, e só quando a pessoa pediu.",
        annotations(read_only_hint = false, destructive_hint = true, open_world_hint = false)
    )]
    async fn maintenance(&self, Parameters(input): Parameters<StopOf>) -> CallToolResult {
        stop("maintenance", input).await
    }

    #[tool(
        description = "Faz uma máquina pausada, desligada ou em manutenção voltar a pegar builds. Só com uma chave de administrador, e só quando a pessoa pediu.",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn resume(&self, Parameters(input): Parameters<MachineOf>) -> CallToolResult {
        blocking(move |server| crate::machines::act(server, "resume", &input.name, &json!({}))).await
    }

    #[tool(
        description = "Confere um pipeline (.rpw.toml, ou Jenkinsfile e azure-pipelines.yml pelo nome do arquivo) sem servidor: os erros com a linha, os passos que nenhum plugin do Raven Pennyworth oferece e o que a máquina precisa ter.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn validar_pipeline(&self, Parameters(input): Parameters<PipelineText>) -> CallToolResult {
        let name = input.arquivo.unwrap_or_else(|| rpw_plugin_format_toml::FILE_NAME.to_owned());
        answer(
            crate::ia::check(&name, &input.texto)
                .and_then(|(format, errors)| {
                    let needed = crate::ia::needs(&name, &input.texto)?;
                    let needed: Vec<String> = needed.iter().map(|one| one.words()).collect();
                    Ok(json!({ "formato": format, "valido": errors.is_empty(), "erros": errors, "requisitos": needed }))
                })
                .map_err(|e: CiError| Refused::local(e.to_string())),
        )
    }

    #[tool(
        description = "Converte um Jenkinsfile declarativo em .rpw.toml e lista, com a linha, o que não converteu e por quê.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn converter_jenkinsfile(&self, Parameters(input): Parameters<JenkinsfileText>) -> CallToolResult {
        converted(&rpw_plugin_format_jenkinsfile::convert(&input.texto))
    }

    #[tool(
        description = "Converte um azure-pipelines.yml desta máquina em .rpw.toml, para uma branch, e lista, com a linha, o que não converteu e por quê. O Raven Pennyworth também roda o arquivo como ele é, sem converter.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn converter_azure_pipelines(&self, Parameters(input): Parameters<AzureFile>) -> CallToolResult {
        let path = std::path::Path::new(&input.arquivo);
        let branch = input.branch.as_deref();
        match rpw_plugin_format_azure_pipelines::convert_file(path, branch, input.ajustes.as_ref()) {
            Ok(conversion) => converted(&conversion),
            Err(why) => answer(Err(Refused::local(why))),
        }
    }

    #[tool(
        description = "O JSON Schema do .rpw.toml: cada campo do arquivo, do estágio e do passo, com o tipo e o que faz.",
        annotations(read_only_hint = true, open_world_hint = false)
    )]
    fn esquema_pipeline(&self, Parameters(_): Parameters<Nothing>) -> CallToolResult {
        CallToolResult::structured(rpw_plugin_format_toml::schema())
    }

    #[tool(
        description = "Baixa para uma pasta os artefatos de um build, o log inteiro (log.txt) e o resumo (resumo.md), para anexar a um PR; responde os caminhos. Com pr, também comenta o resumo.md nesse PR pelo gh deste computador (só quando a pessoa pediu).",
        annotations(read_only_hint = false, destructive_hint = false, open_world_hint = false)
    )]
    async fn evidencia(&self, Parameters(input): Parameters<EvidenceOf>) -> CallToolResult {
        blocking(move |server| {
            crate::remote::evidencia_json(
                server,
                &input.job,
                input.numero,
                &PathBuf::from(&input.pasta),
                input.pr,
            )
        })
        .await
    }
}

#[tool_handler(router = self.router)]
impl ServerHandler for RpwServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("rpw", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}

/// Whether the key the server is reached with is only of a reader: it has neither the role
/// Executores nor Administradores. A server that does not answer is not a reader: each tool says
/// why it fails.
fn is_reader() -> bool {
    match Server::new(None).get("/api/me", &[]) {
        Ok(me) => !me
            .get("roles")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|role| role == rpw_plugin_api::ROLE_RUN || role == rpw_plugin_api::ROLE_ADMIN),
        Err(_) => false,
    }
}

/// Serves the tools over standard input and output until the client closes them.
pub fn serve() -> Result<i32, CiError> {
    let reader = is_reader();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| CiError::failed(e.to_string()))?;
    runtime.block_on(async move {
        let service = RpwServer::new(reader)
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| CiError::failed(format!("o MCP não começou: {e}")))?;
        service.waiting().await.map_err(|e| CiError::failed(e.to_string()))?;
        Ok::<(), CiError>(())
    })?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reader_sees_no_tool_that_acts() {
        let names = |server: &RpwServer| -> Vec<String> {
            server.router.list_all().into_iter().map(|tool| tool.name.to_string()).collect()
        };
        let all = names(&RpwServer::new(false));
        for tool in ACTING {
            assert!(all.iter().any(|name| name == tool), "{tool} in {all:?}");
        }
        assert_eq!(all.len(), 23, "{all:?}");
        let read = names(&RpwServer::new(true));
        assert_eq!(read.len(), 15, "{read:?}");
        assert!(!read.iter().any(|name| ACTING.contains(&name.as_str())), "{read:?}");
    }
}
