//! The command line: the manager of plugins (`rpw plugins …`) and the commands plugins bring.

use std::io::Write;
use std::path::PathBuf;

use rpw_core::{Ci, DATABASE_FILE, Memory, Origin, PLUGINS_DIR, PluginState, PluginView};
use rpw_plugin_api::{CiError, Permission};

use crate::versao;

/// The folder of data when neither `--dados` nor `RPW_HOME` says one (#952): the user's home
/// when it is itself a folder of data, as `/var/lib/rpw` is for the user `rpw` of the
/// RPM (so `sudo -u rpw rpw plugins listar` reads the service's folder, though `sudo`
/// clears the environment); otherwise `~/.rpw`, or the `~/.raven-ci` of before #1140 when only
/// that one exists.
fn default_data() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| {
            home.join(DATABASE_FILE).is_file()
                || home.join(rpw_plugin_api::legado::OLD_DATABASE_FILE).is_file()
        })
        .unwrap_or_else(|| {
            let home = versao::APP.home();
            home.parent().map_or(home.clone(), rpw_plugin_api::legado::home_data)
        })
}

/// What `rpw` says when it is asked wrong.
pub const USAGE: &str = "uso: rpw [--dados PASTA] [--plugins PASTA]… [--format json] <comando>
  plugins listar          todos os plugins, com o estado de cada um
  plugins info NOME       versão, dependências, permissões, configuração e memória
  plugins ligar NOME      liga o plugin (na pasta de dados; com --servidor URL, no servidor no ar)
  plugins desligar NOME   desliga o plugin e os que precisam dele (idem)
  plugins compilar PASTA  compila um plugin em Rust (traits padrão) e o instala
  backup criar [PASTA] [--com-chave]
                          guarda jobs, builds, logs, anexos, usuários, credenciais e dados dos
                          plugins, com o servidor no ar; sem PASTA, em <dados>/backups/
  backup ver PASTA        o que um backup tem, conferido
  backup restaurar PASTA  põe o backup no lugar, com o servidor parado; o que havia fica em
                          antes-da-restauracao-<quando>/
                          [--debug] no perfil dev, mais rápido de compilar
  servir [--endereco HOST:PORTA] [--executores N]
                          o servidor: HTTP com login, executores e gatilhos
  servir ... --endereco-rede IP:PORTA
                          uma segunda porta, para a rede local, anunciada por mDNS (0.0.0.0:8091
                          ao lado do 127.0.0.1:8090 que o tailscale serve usa)
  servir ... --painel PASTA   serve o painel do navegador em /painel/
  servir ... --redistribute off|suggest|act
                          a máquina de cada build da fila: não olha, diz onde terminaria antes
                          (o padrão) ou leva o build para lá
  servir ... --capacidade cpu=8,memoria=12G [--pressao-maxima 85%] [--espera-maxima 10m]
                          roda juntos os builds que cabem, pelo que cada pipeline diz usar; acima
                          da pressão nada novo começa, e quem espera demais passa na frente
  usuario criar NOME [--papel Executores|Leitores|Administradores] [--senha-definitiva]
                          cria quem pode entrar; a senha vem na entrada ou, sem ela, sai uma
                          provisória; nos dois casos a pessoa escolhe outra ao entrar, salvo com
                          --senha-definitiva, para automação
  usuario senha NOME      uma senha provisória nova, para quem esqueceu a sua
                          (os dois vão ao servidor com --servidor URL ou RPW_SERVIDOR)
  usuario chave NOME [--nome TEXTO] [--dias N]
                          uma chave de programa para NOME, feita na pasta de dados, na máquina do
                          servidor: a de um Leitores é a que outro servidor guarda em
                          remote_servers; aparece só aqui
  usuario chaves NOME     as chaves de NOME, sem os valores: id, quando foi criada, último uso e
                          quando vence
  usuario revogar-chave NOME CHAVE
                          a chave, pelo nome ou pelo começo do id, deixa de valer na hora; as
                          outras de NOME seguem (os dois vão ao servidor com --servidor URL ou
                          RPW_SERVIDOR)
  credencial criar NOME --tipo token|user-password|ssh-key|arquivo [--descricao TEXTO]
                          guarda no cofre (ou gira); os campos vêm em JSON na entrada
  credencial listar       as credenciais, sem os valores, e quem as usa
  credencial apagar NOME  revoga e apaga
                          (os três vão ao servidor com --servidor URL ou RPW_SERVIDOR)
  rodar JOB [--param NOME=VALOR]... [--prioridade N] [--objetivo TEXTO] [--on MAQUINA]
            [--placement fastest|local-first|spread|stay] [--esperar]
                          pede um build ao servidor; --objetivo diz para que serve (até 200
                          caracteres; sem ele, vale o do job); --on, a única máquina onde ele
                          roda, e --placement, como escolher a máquina; --esperar segue o log
                          até o fim
  status JOB [NUMERO]     o build (o último, sem número): estado, objetivo, a máquina e quando
                          terminaria em cada uma, etapas e anexos
  log JOB NUMERO [--seguir]
                          o log do build; --seguir até ele acabar, saindo com o resultado
  esperar JOB NUMERO... [--ultimo] [--prazo 30m]
                          espera os builds acabarem sem seguir o log; sai com o pior resultado,
                          8 se o prazo passar antes (status JOB N --esperar faz o mesmo)
  drenar [--prazo 30m] [--local] [--cancelar]
                          nenhum build novo começa, e espera os que rodam terminarem; com
                          --local, pela pasta de dados, sem token; --cancelar volta ao normal
  resumo                  cada job com o último build, e a fila
  resumo JOB [NUMERO] [--format json|md]
                          o resumo de um build para ler pouco: o que falhou, as últimas
                          linhas, os testes e os diagnósticos (feito para sessões de IA)
  descobrir [--segundos 3] [--format json]
                          os servidores da rede local, pelo mDNS (Bonjour): os que escutam fora
                          do 127.0.0.1 se anunciam sozinhos (servir --sem-anuncio não)
  avisos [--sessao ID] [--horas 12] [--hook] [--format json]
                          os builds que quebraram (o último de cada job, neste servidor e nos que
                          ele lê) desde a última vez que a sessão soube; --hook é o do plugin do
                          Claude Code: lê o evento na entrada e nunca para a mensagem
  explicar JOB [NUMERO] [--format json]
                          por que o build falhou, escrito por uma IA local (plugin explain)
  evidencia JOB NUMERO PASTA [--pr URL|NUMERO]
                          baixa os artefatos, o log e o resumo.md do build para PASTA; --pr
                          comenta o resumo.md no PR, pelo gh deste computador
                          (estes falam com --servidor URL ou RPW_SERVIDOR,
                          com a chave em RPW_TOKEN; saída 0 ok, 1 o build falhou,
                          2 uso errado, 3 sem servidor, 4 sem permissão, 5 recusado,
                          6 erro local, 7 instável, 8 prazo; com --format json, o erro sai em JSON)
  esquema                 o JSON Schema do .rpw.toml, para escrever um pipeline certo
  validar ARQUIVO [--format json]
                          confere um .rpw.toml, Jenkinsfile ou azure-pipelines.yml sem
                          servidor, com as linhas
  mcp                     o servidor MCP para sessões de IA (Claude Code, Codex), por stdio
  ia [instalar [--servidor URL] [--chave -] [--so-mostrar]]
                          o que uma sessão de IA precisa saber; instalar registra o MCP
  atualizar [--ver] [--esperar]
                          leva o servidor à versão mais nova, pela fila dele; ele reinicia quando
                          nada mais rodar. --ver só diz se há versão nova
  servir ... --sem-atualizacao
                          não procura versão nova; --prazo-atualizacao 1h é quanto os builds que
                          rodam têm para terminar antes de ela esperar uma hora sem nada rodando
  servir ... --manter-dias 30
                          por quantos dias sem uso uma pessoa continua conectada num aparelho (até
                          365); 0 não mantém ninguém
  aplicar ARQUIVO [--remover] [--servidor URL]
                          a configuração como código: jobs, pastas e plugins do arquivo
  servir --config ARQUIVO aplica o arquivo ao subir
  servico instalar|remover|estado [--memoria 1G] [--endereco HOST:PORTA] [--endereco-rede IP:PORTA]
          [--executores N] [--sistema]
          [--painel PASTA] [--config ARQUIVO] [--manter-dias N]
                          o servidor como serviço do sistema (systemd, launchd ou Windows)
  agentes listar|token|remover|modelos|modelo
                          os agentes que rodam os builds fora do servidor
  machines [--format json]
                          as máquinas da frota: carga, memória, executores livres, versão, o que
                          cada uma roda e por que não pega outro build
  machines check          experimenta cada máquina dos modelos de agente: a SSH, o rpw-agent de lá
                          e a volta dele até este servidor; saída 1 se alguma não estiver pronta
  machines pause NOME --for 30m | --until 18:00 [--reason TEXTO] [--cancel-running]
                          a máquina não pega build novo e volta sozinha no fim do prazo (até 7
                          dias); o que roda nela continua, a não ser com --cancel-running, que o
                          cancela e pede de novo, para outra máquina
  machines off|maintenance NOME [--reason TEXTO] [--cancel-running]
                          o mesmo, sem prazo: até machines resume
  machines resume NOME    a máquina volta a pegar builds
  <comando> ...           um comando que um plugin ligado traz
  --self-test             confere o núcleo com um plugin falso de cada ponto
  --versao                a versão";

/// What was asked on the command line.
#[derive(Debug, PartialEq, Eq)]
pub struct Invocation {
    data: PathBuf,
    plugin_dirs: Vec<PathBuf>,
    json: bool,
    words: Vec<String>,
}

impl Invocation {
    /// Reads `args`, the words after the program's name.
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut data = rpw_plugin_api::legado::var_os("RPW_HOME").map(PathBuf::from);
        let mut plugin_dirs = Vec::new();
        let mut json = false;
        let mut words = Vec::new();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--dados" => data = Some(rest.next().ok_or("--dados precisa de uma pasta")?.into()),
                "--plugins" => plugin_dirs.push(rest.next().ok_or("--plugins precisa de uma pasta")?.into()),
                // The commands that speak to a server read their own --format, which also takes
                // md (#1237): after one of them, it stays with its words.
                "--format"
                    if words
                        .first()
                        .is_some_and(|w: &String| crate::remote::COMMANDS.contains(&w.as_str())) =>
                {
                    words.push(arg.clone());
                    words.extend(rest.next().cloned());
                }
                "--format" => match rest.next().map(String::as_str) {
                    Some("json") => json = true,
                    Some("text") => json = false,
                    other => {
                        return Err(format!("--format aceita json ou text, não {}", other.unwrap_or("nada")));
                    }
                },
                // What comes after a command belongs to it, flags included.
                _ if !words.is_empty() && words[0] != "plugins" => words.push(arg.clone()),
                // The options of a word of plugins: plugins compilar PASTA --debug, and the server
                // of plugins ligar NOME --servidor URL (#946).
                "--debug" if words.first().is_some_and(|w| w == "plugins") => words.push(arg.clone()),
                "--servidor" if words.first().is_some_and(|w| w == "plugins") => {
                    words.push(arg.clone());
                    words.push(rest.next().ok_or("--servidor precisa de um endereço")?.clone());
                }
                flag if flag.starts_with("--") => return Err(format!("opção desconhecida: {flag}")),
                _ => words.push(arg.clone()),
            }
        }
        if words.is_empty() {
            return Err("falta o comando".to_owned());
        }
        Ok(Self { data: data.unwrap_or_else(default_data), plugin_dirs, json, words })
    }

    /// Runs it, writing to `out`; the exit code.
    pub fn run(&self, out: &mut dyn Write) -> Result<i32, CiError> {
        // `drenar` speaks to the server, or to its folder with --local (#1153): no core either.
        if self.words.first().is_some_and(|w| w == "drenar") {
            return crate::drenar::run(&self.data, &self.words[1..], self.json, out);
        }
        // The commands that speak to a server open no core on this disk.
        if let Some(said) = crate::remote::run(&self.words, self.json, out) {
            return said;
        }
        // Nor those for sessions of AI: the MCP server, the schema, checking a file (#941).
        if self.words.as_slice() == ["mcp"] {
            return crate::mcp::serve();
        }
        // Nor what is administered on a server that is running: agents, plugins, people (#929).
        if let Some(said) = crate::no_servidor::run(&self.words, self.json, out) {
            return said;
        }
        // The machines of the fleet, as the server sees them (#1215).
        if let Some(said) = crate::machines::run(&self.words, self.json, out) {
            return said;
        }
        if let Some(said) = crate::ia::run(&self.words, self.json, out) {
            return said;
        }
        // The servers on the local network, by mDNS (#1370).
        if let Some(said) = crate::rede::run(&self.words, self.json, out) {
            return said;
        }
        // What broke since a session was last told (#1370), for the hook of the plugin.
        if let Some(said) = crate::avisos::run(&self.words, self.json, out) {
            return said;
        }
        // A backup opens no core: a restore needs the folder with nothing open on it (#917).
        if let [first, rest @ ..] = self.words.as_slice()
            && first == "backup"
        {
            let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
            return crate::backup::run(&self.data, &rest, self.json, out);
        }
        if let [first, rest @ ..] = self.words.as_slice()
            && first == "servico"
        {
            let rest: Vec<&str> = rest.iter().map(String::as_str).collect();
            return crate::service::run(&self.data, &rest, self.json, out);
        }
        // A folder of data that was not there is made now: say where, so a command run with no
        // `--dados` against the wrong folder shows at once (#952).
        if !self.data.join(DATABASE_FILE).exists() {
            let _ = writeln!(std::io::stderr(), "pasta de dados nova em {}", self.data.display());
        }
        let ci = Ci::open(&self.data)?;
        for plugin in crate::plugins::builtin() {
            ci.add_plugin(plugin);
        }
        ci.discover_plugins(&self.data.join(PLUGINS_DIR));
        for dir in &self.plugin_dirs {
            ci.discover_plugins(dir);
        }
        let problems = ci.registry().problems();
        ci.apply_plugins()?;
        let write = |out: &mut dyn Write, text: &str| {
            out.write_all(text.as_bytes()).map_err(|e| CiError::failed(e.to_string()))
        };
        let words: Vec<&str> = self.words.iter().map(String::as_str).collect();
        match words.as_slice() {
            ["plugins", "listar"] => {
                let views = ci.registry().list()?;
                if self.json {
                    write(out, &json(&views)?)?;
                } else {
                    write(out, &list(&views, &problems))?;
                }
                Ok(0)
            }
            ["plugins", "info", name] => match ci.registry().info(name) {
                Ok(view) => {
                    let audit = ci.store().audit_of(name)?;
                    if self.json {
                        let mut value =
                            serde_json::to_value(&view).map_err(|e| CiError::failed(e.to_string()))?;
                        value["audit"] =
                            serde_json::to_value(&audit).map_err(|e| CiError::failed(e.to_string()))?;
                        write(out, &format!("{value:#}\n"))?;
                    } else {
                        write(out, &info(&view, audit.len()))?;
                    }
                    Ok(0)
                }
                Err(why) => {
                    write(out, &format!("{why}\n"))?;
                    Ok(2)
                }
            },
            ["plugins", verb @ ("ligar" | "desligar"), name] => {
                let changes = if *verb == "ligar" { ci.enable_plugin(name) } else { ci.disable_plugin(name) };
                match changes {
                    Ok(changes) => {
                        let state = ci.registry().info(name)?.state;
                        let mut text = format!("{name}: {}\n", state.words());
                        for change in changes.iter().filter(|c| !c.starts_with(&format!("{name} "))) {
                            text.push_str(&format!("  também: {change}\n"));
                        }
                        // The folder of data, not a server that is running: that one only sees it
                        // when it restarts (#946).
                        text.push_str(
                            "  gravado na pasta de dados: um servidor já no ar só vê depois de reiniciar; \
                             com ele no ar, use --servidor URL\n",
                        );
                        write(out, &text)?;
                        Ok(0)
                    }
                    Err(why) => {
                        write(out, &format!("{why}\n"))?;
                        Ok(2)
                    }
                }
            }
            ["plugins", "compilar", folder] => {
                crate::compilar::run(std::path::Path::new(folder), &self.data, false, out)
            }
            ["plugins", "compilar", "--debug", folder] | ["plugins", "compilar", folder, "--debug"] => {
                crate::compilar::run(std::path::Path::new(folder), &self.data, true, out)
            }
            ["plugins", ..] => {
                write(out, &format!("{USAGE}\n"))?;
                Ok(2)
            }
            ["servir", args @ ..] => crate::server::serve(ci, &self.data, args, out),
            ["aplicar", args @ ..] => crate::apply::local(&ci, args, self.json, out),
            ["usuario", "criar", name, args @ ..] => {
                let stdin = std::io::stdin();
                let mut piped = (!std::io::IsTerminal::is_terminal(&stdin)).then(|| stdin.lock());
                let input = piped.as_mut().map(|input| input as &mut dyn std::io::BufRead);
                crate::server::create_user(&self.data, name, args, input, out)
            }
            ["usuario", "senha", name] => crate::server::reset_password(&self.data, name, out),
            ["usuario", "chave", name, args @ ..] => {
                crate::server::user_key(&ci, &self.data, name, args, out)
            }
            ["usuario", "chaves", name] => crate::server::user_keys(&self.data, name, self.json, out),
            ["usuario", "revogar-chave", name, key] => {
                crate::server::revoke_user_key(&ci, &self.data, name, key, self.json, out)
            }
            ["credencial", "criar", name, args @ ..] => {
                let flag = |name: &str| args.iter().position(|a| *a == name).and_then(|at| args.get(at + 1));
                let Some(kind) = flag("--tipo") else {
                    write(out, "diga o tipo: --tipo token, user-password, ssh-key ou arquivo\n")?;
                    return Ok(2);
                };
                let description = flag("--descricao").copied();
                let mut text = String::new();
                std::io::Read::read_to_string(&mut std::io::stdin(), &mut text)
                    .map_err(|e| CiError::failed(e.to_string()))?;
                let Ok(fields) = serde_json::from_str::<serde_json::Value>(&text) else {
                    write(
                        out,
                        "os campos vêm em JSON na entrada: echo '{\"token\": \"...\"}' | rpw credencial criar NOME --tipo token\n",
                    )?;
                    return Ok(2);
                };
                match ci.save_credential(
                    name,
                    kind,
                    &fields,
                    description,
                    std::env::var("USER").ok().as_deref(),
                ) {
                    Ok(()) => {
                        write(out, &format!("{name}: guardada no cofre, do tipo {kind}\n"))?;
                        Ok(0)
                    }
                    Err(why) => {
                        write(out, &format!("{why}\n"))?;
                        Ok(2)
                    }
                }
            }
            ["credencial", "listar"] => {
                let list = ci.credentials()?;
                if self.json {
                    write(out, &json(&list)?)?;
                } else if list.is_empty() {
                    write(out, "nenhuma credencial\n")?;
                } else {
                    for credential in &list {
                        let used = if credential.used_by.is_empty() {
                            String::new()
                        } else {
                            format!("  usada por: {}", credential.used_by.join(", "))
                        };
                        write(
                            out,
                            &format!(
                                "{:<24}{:<16}{}{used}\n",
                                credential.name,
                                credential.kind,
                                credential.description.as_deref().unwrap_or_default()
                            ),
                        )?;
                    }
                }
                Ok(0)
            }
            ["credencial", "apagar", name] => {
                match ci.delete_credential(name, std::env::var("USER").ok().as_deref()) {
                    Ok(()) => {
                        write(out, &format!("{name}: revogada e apagada\n"))?;
                        Ok(0)
                    }
                    Err(why) => {
                        write(out, &format!("{why}\n"))?;
                        Ok(2)
                    }
                }
            }
            ["credencial", ..] => {
                write(out, &format!("{USAGE}\n"))?;
                Ok(2)
            }
            ["usuario", ..] => {
                write(out, &format!("{USAGE}\n"))?;
                Ok(2)
            }
            ["agentes", args @ ..] => crate::agentes::command(&ci, args, self.json, out),
            [name, args @ ..] => {
                let command = ci
                    .registry()
                    .on()
                    .iter()
                    .flat_map(|plugin| plugin.cli_commands())
                    .find(|c| c.name() == *name);
                match command {
                    Some(command) => {
                        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
                        command.run(&args, out)
                    }
                    None => {
                        let known: Vec<String> = ci
                            .registry()
                            .on()
                            .iter()
                            .flat_map(|plugin| plugin.cli_commands())
                            .map(|c| format!("  {:<22}{}", c.name(), c.summary()))
                            .collect();
                        let mut text = format!("não há o comando {name}: nenhum plugin ligado o traz\n");
                        if !known.is_empty() {
                            text.push_str("os comandos dos plugins ligados:\n");
                            text.push_str(&known.join("\n"));
                            text.push('\n');
                        }
                        write(out, &text)?;
                        Ok(2)
                    }
                }
            }
            [] => Ok(2),
        }
    }
}

fn json(value: &impl serde::Serialize) -> Result<String, CiError> {
    serde_json::to_string_pretty(value).map(|text| text + "\n").map_err(|e| CiError::failed(e.to_string()))
}

fn origin(view: &PluginView) -> &'static str {
    match view.origin {
        Origin::Embedded => "embutido",
        Origin::External(_) => "externo",
    }
}

fn points(view: &PluginView) -> String {
    if view.points.is_empty() {
        "-".to_owned()
    } else {
        view.points.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
    }
}

fn permissions(list: &[Permission]) -> String {
    if list.is_empty() {
        "nenhuma".to_owned()
    } else {
        list.iter().map(|p| p.name()).collect::<Vec<_>>().join(", ")
    }
}

/// The list of plugins, one per line, with the problems found looking for them.
fn list(views: &[PluginView], problems: &[String]) -> String {
    let mut text = String::new();
    if views.is_empty() {
        text.push_str("nenhum plugin: o núcleo sobe, mas não tem o que rodar\n");
    }
    // The widest name and two spaces: `format-azure-pipelines` has 22 letters.
    let width = views.iter().map(|view| view.name.chars().count()).max().unwrap_or(0) + 2;
    for view in views {
        text.push_str(&format!(
            "{:<width$}{:<9}{:<10}{:<11}{}\n",
            view.name,
            view.version.as_deref().unwrap_or("-"),
            origin(view),
            match view.state {
                PluginState::On => "ligado",
                PluginState::Off => "desligado",
                PluginState::Refused(_) => "recusado",
            },
            points(view)
        ));
        if let PluginState::Refused(why) = &view.state {
            text.push_str(&format!("  {why}\n"));
        }
    }
    for problem in problems {
        text.push_str(&format!("não carregado: {problem}\n"));
    }
    text
}

/// One plugin in full.
fn info(view: &PluginView, audited: usize) -> String {
    let mut text = format!("{} {}\n", view.name, view.version.as_deref().unwrap_or("(sem versão)"));
    if !view.summary.is_empty() {
        text.push_str(&format!("  {}\n", view.summary));
    }
    let from = match &view.origin {
        Origin::Embedded => "embutido no servidor".to_owned(),
        Origin::External(folder) => format!("externo, em {}", folder.display()),
    };
    text.push_str(&format!("origem:        {from}\n"));
    text.push_str(&format!("estado:        {}\n", view.state.words()));
    text.push_str(&format!("pontos:        {}\n", points(view)));
    let mut needs: Vec<String> = view.dependencies.clone();
    needs.extend(view.requires.iter().map(|r| format!("{} ({})", r.plugin, r.accepts)));
    text.push_str(&format!(
        "depende de:    {}\n",
        if needs.is_empty() { "nada".to_owned() } else { needs.join(", ") }
    ));
    text.push_str(&format!(
        "permissões:    declaradas {}; concedidas {}\n",
        permissions(&view.declared),
        permissions(&view.granted)
    ));
    text.push_str(&format!("configuração:  {}\n", view.settings));
    let memory = match view.memory {
        Memory::Shared => "dividida com o servidor (embutido)".to_owned(),
        Memory::NotRunning => "0 (o programa não está rodando agora)".to_owned(),
        Memory::Bytes(bytes) => format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0)),
        Memory::Unknown => "o sistema não diz".to_owned(),
    };
    text.push_str(&format!("memória:       {memory}\n"));
    text.push_str(&format!("auditoria:     {audited} pedidos registrados\n"));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn the_options_come_before_the_command_and_its_words_after() {
        let invocation = Invocation::parse(&args(&[
            "--dados",
            "/d",
            "--plugins",
            "/p",
            "--format",
            "json",
            "plugins",
            "listar",
        ]))
        .expect("reads");
        assert_eq!(invocation.data, PathBuf::from("/d"));
        assert_eq!(invocation.plugin_dirs, [PathBuf::from("/p")]);
        assert!(invocation.json);
        let command =
            Invocation::parse(&args(&["--dados", "/d", "converter", "--saida", "x"])).expect("reads");
        assert_eq!(command.words, ["converter", "--saida", "x"], "a plugin's command keeps its own flags");
        assert!(Invocation::parse(&args(&["--inventado"])).is_err());
        // A command of the server keeps a --format that comes after it (#1237).
        let summary = Invocation::parse(&args(&["resumo", "loja", "1", "--format", "md"])).expect("reads");
        assert_eq!(summary.words, ["resumo", "loja", "1", "--format", "md"]);
        assert!(!summary.json);
        let before = Invocation::parse(&args(&["--format", "json", "resumo", "loja"])).expect("reads");
        assert_eq!(before.words, ["resumo", "loja"]);
        assert!(before.json, "before the command, it is for every command");
        let validar = Invocation::parse(&args(&["validar", "a.toml", "--format", "json"])).expect("reads");
        assert_eq!(validar.words, ["validar", "a.toml"]);
        assert!(validar.json, "the other commands still read it here");
        assert!(Invocation::parse(&args(&["--dados"])).is_err());
        assert!(Invocation::parse(&[]).is_err());
    }
}
