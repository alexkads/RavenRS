//! The JSON Schema of `.rpw.toml` (#941): what an editor or a session of AI reads to write a
//! pipeline right the first time.
//!
//! # How it stays true
//!
//! Each table of the schema lists exactly the fields the reader takes, from the same lists
//! ([`read::TOP`](crate::read), `STAGE`, `STEP`…): a field the reader learns and the schema does not
//! describe fails the test of this module, and so does one the schema has and the reader refuses.
//! The examples of the guides are read both ways in `tests/schema.rs`, and the two have to agree.
//!
//! The schema says the shape: names, types, which values a field takes. What only reading says,
//! such as a duration that does not parse or two stages with one name, `rpw validar` says,
//! with the line.

use rpw_plugin_api::Yield;
use serde_json::{Map, Value, json};

use crate::placing::{AGENT, PLACEMENT, STRATEGIES, WEIGHTS};
use crate::read::{
    BRANCH, CONTAINER, CREDENTIAL_FILE, LOCK, PARAMETER, PIPELINE, POST, RESOURCES, SHELLS, STAGE, STEP,
    STEP_WHEN, TOP, WHEN,
};

/// A period as the house writes it.
fn duration(what: &str) -> Value {
    json!({ "type": "string", "pattern": "^([0-9]+(ms|s|m|h|d))+$", "description": format!("{what}: 30s, 10m, 1h30m, 500ms") })
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn texts(description: &str) -> Value {
    json!({ "oneOf": [{ "type": "string" }, { "type": "array", "items": { "type": "string" } }], "description": description })
}

fn integer(description: &str) -> Value {
    json!({ "type": "integer", "description": description })
}

/// `yield`, with what it means `here` (#1438).
fn yields(here: &str) -> Value {
    json!({ "enum": Yield::NAMES, "description": format!(
        "{here}: yes (quando não dito) cede a CPU a um build de prioridade maior que chega à máquina, e a recebe de volta quando ele termina; no nunca tem o peso baixado; exclusive não divide a máquina, para o que mede tempo: no pipeline, o build inteiro; num estágio ou passo, o estágio enquanto roda"
    ) })
}

fn boolean(description: &str) -> Value {
    json!({ "type": "boolean", "description": description })
}

/// A table with exactly `fields`, each described by `describe`; `required` are needed.
fn table(fields: &[&str], required: &[&str], description: &str, describe: impl Fn(&str) -> Value) -> Value {
    let properties: Map<String, Value> =
        fields.iter().map(|field| ((*field).to_owned(), describe(field))).collect();
    let mut table = json!({
        "type": "object",
        "description": description,
        "additionalProperties": false,
        "properties": properties,
    });
    if !required.is_empty() {
        table["required"] = json!(required);
    }
    table
}

fn credentials() -> Value {
    json!({
        "type": "object",
        "description": "Variáveis do comando com credenciais do cofre: \"nome\", \"nome:campo\" ou { file = \"nome\" }",
        "propertyNames": { "pattern": "^[A-Za-z_][A-Za-z0-9_]*$" },
        "additionalProperties": { "oneOf": [
            { "type": "string", "description": "nome, ou nome:campo" },
            table(CREDENTIAL_FILE, &["file"], "Um arquivo secreto, só do dono, com o caminho na variável", |field| match field {
                "file" => text("A credencial"),
                "name" => text("O nome do arquivo (o da variável, quando não dito)"),
                _ => json!({}),
            }),
        ]},
    })
}

/// `unstable = [3]`: the exit codes that leave the build unstable (#947), or `true` for any.
fn unstable() -> Value {
    json!({
        "oneOf": [
            { "type": "boolean", "description": "true: qualquer código que não seja 0" },
            { "type": "array", "items": { "type": "integer", "minimum": 1, "maximum": 255 } },
        ],
        "description": "Códigos de saída que deixam o build instável (amarelo) e seguem, como o unstable() do Jenkins; true é qualquer um",
    })
}

/// `env = { … }` of a stage or of a step.
fn env(description: &str) -> Value {
    json!({
        "type": "object",
        "description": description,
        "propertyNames": { "pattern": "^[A-Za-z_][A-Za-z0-9_]*$" },
        "additionalProperties": { "type": "string" },
    })
}

/// A `when` with `fields`.
fn when(fields: &[&str], description: &str) -> Value {
    let said = table(fields, &[], description, |field| match field {
        "branch" => texts("A branch, ou a lista; um padrão que acaba em * pega o começo"),
        "pull_request" => boolean("Só num pull request (true) ou só numa branch (false)"),
        "parameter" => text("Um parâmetro bool que tem de ser verdadeiro"),
        "result" => json!({
            "enum": ["success", "failure", "always"],
            "description": "Como tem de ter terminado o que veio antes: sem falha (o padrão), com falha, ou de qualquer jeito",
        }),
        "only_needs" => boolean(
            "Só conta o que fizeram os estágios de needs, e um deles tem de ter rodado; o que falhou antes deles não conta",
        ),
        _ => json!({}),
    });
    json!({ "oneOf": [condition(), said] })
}

fn condition() -> Value {
    text(
        "Uma condição sobre a máquina e os parâmetros, decidida na máquina do build: os == 'linux', cpus >= 8, machine == 'nome', params.E2E; junte com && e ||",
    )
}

/// `[placement]`: how the machine is chosen (#1216).
fn placement() -> Value {
    table(PLACEMENT, &[], "Como escolher entre as máquinas que servem", |field| match field {
        "strategy" => {
            json!({ "enum": STRATEGIES, "description": "fastest (o padrão): a que termina antes; local-first: a do pedido, até max_wait; spread: a menos ocupada; stay: nunca sai" })
        }
        "min_gain" => {
            json!({ "type": "string", "pattern": "^[0-9]{1,2}%$", "description": "Quanto antes tem de terminar para mudar de máquina: \"20%\" quando não dito" })
        }
        "min_gain_secs" => integer("E quantos segundos antes, no mínimo: 60 quando não dito"),
        "max_moves" => integer("Quantas vezes um build na fila muda de máquina: 2 quando não dito"),
        "max_wait" => duration("Quanto espera na fila antes de aceitar qualquer máquina que comece antes"),
        "avoid" => texts("Máquinas ou etiquetas que só servem se não houver outra"),
        "weights" => {
            table(WEIGHTS, &[], "Quanto cada coisa pesa na previsão, de 0 a 10; 1 é o normal", |field| {
                let what = match field {
                    "memory" => "A falta de memória livre",
                    "cpu" => "A CPU ocupada",
                    _ => "O cache de compilação ainda quente",
                };
                json!({ "type": "number", "minimum": 0, "maximum": 10, "description": what })
            })
        }
        "decide" => text(
            "Um comando que recebe as candidatas em JSON na entrada e escreve o nome da escolhida; sem rede, até 2 s",
        ),
        _ => json!({}),
    })
}

fn step() -> Value {
    json!({ "oneOf": [
        { "type": "string", "description": "Um comando, rodado por sh -e -c" },
        table(STEP, &[], "Um passo: diz um, e só um, de sh, cargo ou uses", |field| match field {
            "sh" => text("O comando"),
            "cargo" => text("As palavras depois de cargo: test -p site"),
            "uses" => text("O passo de um plugin: plugin/passo, como kubernetes/kubectl"),
            "with" => json!({ "type": "object", "description": "Os parâmetros do passo de uses" }),
            "name" => text("O que o painel e o log mostram"),
            "when" => when(STEP_WHEN, "Quando o passo roda: toda condição dada tem de valer"),
            "env" => env("Variáveis só deste passo; vencem as do estágio e as do build"),
            "dir" => text("A pasta do passo, dentro do workspace"),
            "shell" => json!({ "enum": SHELLS, "description": "Quem lê o comando: sh quando não dito; num contêiner, sh ou bash" }),
            "expand" => boolean("Troca $(NOME) pela variável antes de rodar, como o Azure Pipelines"),
            "timeout" => duration("O limite do passo"),
            "retry" => integer("Quantas vezes mais o passo é tentado quando falha"),
            "nice" => integer("A prioridade: nice -n N (Linux e macOS)"),
            "credentials" => credentials(),
            "keep_daemons" => boolean("Deixa vivo o que o comando deixou rodando"),
            "yield" => yields("Se este passo cede a CPU; vence o do estágio"),
            "activity_dir" => text("A pasta cujos arquivos escritos a atividade do passo conta: no workspace ou na pasta temporária"),
            "waits_device" => boolean("O passo espera um celular ou emulador: com a CPU do host parada, não é dito parado. Sem dizer, vale para quem roda adb ou simctl"),
            "unstable" => unstable(),
            _ => json!({}),
        }),
    ]})
}

fn steps() -> Value {
    json!({ "type": "array", "items": step(), "description": "Os passos, em ordem" })
}

fn cores(description: &str) -> Value {
    json!({ "type": "integer", "minimum": 1, "maximum": 1024, "description": description })
}

fn resources() -> Value {
    table(RESOURCES, &[], "cpu, memory ou os dois", |field| match field {
        "cpu" => cores(
            "Quantos núcleos: 1 quando não dito. Os passos recebem CARGO_BUILD_JOBS, NEXTEST_TEST_THREADS e RPW_NUCLEOS com eles",
        ),
        "memory" => text("Quanta memória: 6G, 512M"),
        "when" => json!({ "oneOf": [
            { "type": "string", "description": "Uma condição sobre os parâmetros: params.MODO == 'lint'" },
            table(&["parameter"], &["parameter"], "Um parâmetro bool que tem de ser verdadeiro", |_| text("O parâmetro")),
        ]}),
        _ => json!({}),
    })
}

fn stage() -> Value {
    table(STAGE, &["name"], "Um estágio: steps ou parallel", |field| match field {
        "name" => text("O nome, um por estágio"),
        "steps" => steps(),
        "fail_fast" => boolean("Com parallel: false deixa os outros ramos terminarem quando um falha"),
        "parallel" => json!({ "type": "array", "description": "Ramos no lugar de steps", "items":
        table(BRANCH, &["name", "steps"], "Um ramo", |field| match field {
            "name" => text("O nome do ramo"),
            "steps" => steps(),
            _ => json!({}),
        })}),
        "needs" => texts("Os estágios que têm de terminar antes; sem isso, o de cima; [] começa já"),
        "when" => when(WHEN, "Quando o estágio roda: toda condição dada tem de valer"),
        "env" => env("Variáveis de todo passo do estágio; vencem as do build"),
        "timeout" => duration("O limite de cada passo do estágio"),
        "retry" => integer("Quantas vezes mais cada passo é tentado"),
        "lock" => json!({ "oneOf": [
            text("Uma trava: um build por vez a segura (plugin lock)"),
            table(LOCK, &["name"], "Uma trava num arquivo dito, que scripts de fora também seguram com flock", |field| match field {
                "name" => text("O nome da trava"),
                "path" => text("O arquivo da trava; ~/ é a pasta do usuário de quem roda o passo"),
                _ => json!({}),
            }),
        ]}),
        "nice" => integer("Cada sh roda com nice -n N"),
        "yield" => yields("Se os passos do estágio cedem a CPU; vence o do pipeline"),
        "container" => {
            table(CONTAINER, &["image"], "Cada sh roda na imagem (plugin docker)", |field| match field {
                "image" => text("A imagem"),
                "args" => texts("Mais palavras do docker run"),
                "env" => {
                    json!({ "type": "object", "additionalProperties": { "type": "string" }, "description": "Variáveis do contêiner" })
                }
                _ => json!({}),
            })
        }
        "credentials" => credentials(),
        "unstable" => unstable(),
        _ => json!({}),
    })
}

/// The JSON Schema of `.rpw.toml`.
pub fn schema() -> Value {
    let mut root = table(TOP, &["stages"], "O pipeline de um job do Raven Pennyworth: .rpw.toml", |field| {
        match field {
            "pipeline" => table(PIPELINE, &[], "O build inteiro", |field| match field {
                "description" => text(
                    "Para que serve o job, em uma frase: o painel, o resumo e o MCP mostram; o description do job em rpw.toml vence este",
                ),
                "timeout" => duration("O limite do build inteiro"),
                "keep" => integer("Quantos builds o job guarda"),
                "keep_daemons" => boolean("Deixa vivo o que o build deixou rodando, só dizendo o quê"),
                "yield" => yields("Se o build cede a CPU, para os estágios e passos que não dizem"),
                "agent" => json!({ "description": "Onde o build roda", "oneOf": [
                    { "const": "any" },
                    table(AGENT, &[], "No máximo um de label, docker ou kubernetes; ou o que a máquina precisa ter", |field| match field {
                        "label" => text("Um agente com este rótulo"),
                        "requires" => texts("O que a máquina tem de ter: os:linux, arch:arm64, tool:cargo, plugin:docker ou um rótulo. Dito, nada é deduzido dos passos"),
                        "prefers" => texts("O que é melhor que tenha, como host:nome ou qualquer etiqueta"),
                        "pin" => boolean("O build não muda de máquina depois de entrar na fila"),
                        "redistribute" => boolean("false deixa o job fora da redistribuição"),
                        "docker" => json!({ "type": "object", "description": "Um agente num contêiner: image, network, args, tentativas…" }),
                        "kubernetes" => json!({ "type": "object", "description": "Um agente num pod" }),
                        _ => json!({}),
                    }),
                ]}),
                "weight" => cores("Quantos núcleos o build usa; o mesmo que resources = { cpu = N }"),
                "resources" => json!({
                    "description": "Quanto da máquina o build usa, para o servidor rodar juntos os que cabem: uma tabela, ou uma lista em que vale a primeira cujo when vale",
                    "oneOf": [resources(), { "type": "array", "items": resources(), "minItems": 1 }],
                }),
                _ => json!({}),
            }),
            "placement" => placement(),
            "environment" => {
                json!({ "type": "object", "additionalProperties": { "type": "string" }, "description": "Variáveis de todo passo" })
            }
            "parameters" => {
                json!({ "type": "array", "description": "O que quem pede o build informa", "items":
                table(PARAMETER, &["name"], "Um parâmetro", |field| match field {
                    "name" => text("O nome, que vira variável do build"),
                    "type" => json!({ "enum": ["bool", "text", "choice", "choices", "checkout"], "description": "text quando não dito; choices guarda várias das choices, como lista; checkout é a pasta de um repositório, que outra máquina consegue trazer" }),
                    "default" => json!({ "description": "O valor quando não informado" }),
                    "description" => text("O que o painel mostra"),
                    "choices" => json!({ "type": "array", "items": { "type": "string" }, "description": "As opções de um choice" }),
                    _ => json!({}),
                })})
            }
            "stages" => {
                json!({ "type": "array", "minItems": 1, "items": stage(), "description": "Os estágios, em ordem" })
            }
            "post" => {
                table(POST, &[], "O que roda no fim, na mesma pasta e no mesmo log", |field| match field {
                    "always" => steps(),
                    "success" => steps(),
                    "failure" => steps(),
                    _ => json!({}),
                })
            }
            "artifacts" => texts("O que o build guarda, por padrão de caminho (plugin artifacts)"),
            "junit" => texts("Os relatórios de teste JUnit (plugin junit)"),
            "metrics" => boolean(
                "Guarda com o build o que os passos medem: ::metrica nome=valor [unidade] e $RPW_METRICAS (plugin metrics)",
            ),
            _ => json!({}),
        }
    });
    root["$schema"] = json!("https://json-schema.org/draft/2020-12/schema");
    root["$id"] =
        json!("https://github.com/alexkads/RavenRS/tree/master/tools/raven-pennyworth/docs/pipeline.md");
    root["title"] = json!(".rpw.toml");
    root
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every table of the schema has exactly the fields its list has, each described.
    #[test]
    fn every_field_the_reader_takes_is_in_the_schema_and_described() {
        let root = schema();
        let stage = &root["properties"]["stages"]["items"];
        let step = &stage["properties"]["steps"]["items"]["oneOf"][1];
        let tables: [(&str, &Value, &[&str]); 14] = [
            ("o arquivo", &root, TOP),
            ("pipeline", &root["properties"]["pipeline"], PIPELINE),
            ("resources", &root["properties"]["pipeline"]["properties"]["resources"]["oneOf"][0], RESOURCES),
            ("stage", stage, STAGE),
            ("agent", &root["properties"]["pipeline"]["properties"]["agent"]["oneOf"][1], AGENT),
            ("placement", &root["properties"]["placement"], PLACEMENT),
            ("weights", &root["properties"]["placement"]["properties"]["weights"], WEIGHTS),
            ("when", &stage["properties"]["when"]["oneOf"][1], WHEN),
            ("step", step, STEP),
            ("when do passo", &step["properties"]["when"]["oneOf"][1], STEP_WHEN),
            ("parameter", &root["properties"]["parameters"]["items"], PARAMETER),
            ("branch", &stage["properties"]["parallel"]["items"], BRANCH),
            ("container", &stage["properties"]["container"], CONTAINER),
            ("post", &root["properties"]["post"], POST),
        ];
        for (name, table, fields) in tables {
            let properties =
                table["properties"].as_object().unwrap_or_else(|| panic!("{name} has no properties"));
            let mut have: Vec<&str> = properties.keys().map(String::as_str).collect();
            let mut want = fields.to_vec();
            have.sort_unstable();
            want.sort_unstable();
            assert_eq!(have, want, "{name}");
            for (field, value) in properties {
                assert!(value != &json!({}), "{name}.{field} is not described");
            }
            assert_eq!(table["additionalProperties"], false, "{name}");
        }
    }
}
