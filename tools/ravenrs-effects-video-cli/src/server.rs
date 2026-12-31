//! The MCP server of `ravenrs-effects-video-cli mcp`: every tool of the engine's own server,
//! passed through as it is, plus the tools of this crate (the projector, `check_video`,
//! `make_video`), prompts any MCP client lists and uses (`projetor_vintage`, `ajustar_estilo`,
//! `trocar_trilha`) and resources (the recipes, the open project and the last preview).

use std::cell::Cell;
use std::collections::VecDeque;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

use serde_json::{Value, json};

use crate::agent::{Agent, Brain, Cancel};
use crate::engine::{self, Advance, Engine, EngineError, Reply, Session, Start, Watch};
use crate::pieces::{self, Brand, ExportFormat, LogoReveal, LowerThird};
use crate::pipeline::{self, VideoRequest};
use crate::projector::{self, Format, Options, Order, Style, Wall};
use crate::quality::Limits;
use crate::storyboard;
use crate::templates::{self, Entry, TitleCard};

/// How the server runs.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerOptions {
    /// The engine: the embedded one, or an `effectcraft-cli` program.
    pub engine: Engine,
    /// The folder the engine may read and write.
    pub workdir: PathBuf,
    /// A project to open at the start, inside the folder, when it exists.
    pub project: Option<PathBuf>,
    /// Auto-save the engine's work, so a dropped session loses nothing.
    pub autosave: bool,
    /// Let `run_script` run, inside the folder only (`mcp --allow-scripts`).
    pub allow_scripts: bool,
    /// Drive the open EffectCraft window (`mcp --window`): the engine's `screenshot` and `ui_*`
    /// tools are listed only then.
    pub window: bool,
    /// Render on the GPU (`mcp --gpu`): the embedded engine attaches its own compositor, and
    /// falls back to the CPU when no adapter answers.
    pub gpu: bool,
}

/// What `run_script` answers when the server was started without `--allow-scripts`.
pub const SCRIPTS_OFF: &str = "run_script está desligado: inicie com `ravenrs-effects-video-cli mcp --allow-scripts` (o script só lê e grava dentro da pasta de trabalho, e cada comando dele é conferido)";

/// The recipes and pitfalls of the engine, summed up for a model.
pub const RECIPES: &str = include_str!("receitas.md");

/// The server: one engine session, kept for the whole connection.
#[derive(Debug)]
pub struct Server {
    options: ServerOptions,
    session: Session,
    engine_tools: Vec<Value>,
    last_preview: Option<(String, String)>,
}

/// The tools of this crate, as `tools/list` gives them.
fn own_tools() -> Vec<Value> {
    let text = |d: &str| json!({ "type": "string", "description": d });
    vec![
        json!({ "name": "projector_gallery", "title": "Galeria de projetor vintage",
            "description": "Monta, sem IA e do mesmo jeito sempre, a galeria de um projetor de slides vintage com as fotos de uma pasta (troca com escuro e clack, foco, luz tremida, grão, vinheta e cor) e, com out, renderiza o MP4. Depois ajuste com projector_style e projector_burn.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["folder"], "properties": {
                "folder": text("pasta das fotos, dentro da pasta de trabalho"),
                "out": text("MP4 a gravar, dentro da pasta de trabalho (opcional)"),
                "style": { "type": "string", "enum": ["quente", "desbotado", "prata"] },
                "seconds": { "type": "number", "description": "segundos de cada slide (padrão 5)" },
                "order": { "type": "string", "enum": ["nome", "data", "aleatória"] },
                "format": { "type": "string", "enum": Format::NAMES },
                "burn_last": { "type": "boolean", "description": "o último slide emperra e queima" },
                "music": text("trilha sob o projetor, dentro da pasta de trabalho; abaixa a cada clack"),
                "captions": text("CSV de legendas (foto,legenda), dentro da pasta de trabalho"),
                "lens": { "type": "boolean", "description": "a lente do projetor curva um pouco a imagem" },
                "dust": { "type": "boolean", "description": "poeira e fiapo presos a cada slide (efeito Film Dust)" },
                "grain": { "type": "boolean", "description": "o chuvisco do filme sobre tudo (Add Grain, padrão ligado); false deixa a imagem limpa" },
                "wall": { "type": "string", "enum": Wall::NAMES, "description": "onde a projeção cai: escuro (padrão), parede (reboco e a luz em volta), tela (tela de projeção) ou sala-3d (a sala vista de lado, em 3D, na composição Sala)" } } } }),
        json!({ "name": "projector_style", "title": "Estilo da galeria",
            "description": "Muda só a cor da galeria aberta (uma camada de ajuste), sem refazer o resto; um undo desfaz.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["style"], "properties": {
                "style": { "type": "string", "enum": ["quente", "desbotado", "prata"] } } } }),
        json!({ "name": "projector_burn", "title": "Slide que queima",
            "description": "Faz um slide da galeria aberta emperrar e queimar no último segundo e meio (Film Burn só nele).",
            "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
                "slide": { "type": "integer", "description": "número do slide, de 1; o último quando falta" } } } }),
        json!({ "name": "check_video", "title": "Conferir vídeo",
            "description": "Confere um MP4 da pasta de trabalho lendo o próprio arquivo: duração, tamanho, fps, se tem som, uma folha de contato de oito instantes (gravada ao lado como <nome>.frames.png) e a régua do vídeo final, medida em todos os quadros e amostras: clarões (até 3 por segundo), volume (-15 a -13 LUFS), pico (até -1 dB), trecho parado (menos de 1,5 s) e subgrave. Responde com erro quando alguma medida reprova, dizendo qual e quanto: corrija e confira de novo. Uma peça muda ou parada de propósito se confere com silent e still: 0. Chame antes de dizer que o vídeo está pronto.",
            "annotations": { "readOnlyHint": false },
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["path"], "properties": {
                "path": text("o MP4"),
                "flashes": { "type": "number", "description": "clarões por segundo aceitos (padrão 3)" },
                "lufs": text("volume aceito, MIN..MAX em LUFS (padrão -15..-13), ou um alvo só, com 1 LU para cada lado"),
                "peak": { "type": "number", "description": "pico aceito, em dB (padrão -1)" },
                "still": { "type": "number", "description": "segundos de imagem parada a partir dos quais reprova (padrão 1.5); 0 não julga" },
                "sub_bass": { "type": "number", "description": "% da energia abaixo de 60 Hz aceita; sem isto o subgrave só é medido" },
                "silent": { "type": "boolean", "description": "o vídeo não tem som de propósito" } } } }),
        json!({ "name": "export", "title": "Renderizar",
            "description": "Salva o projeto aberto ao lado da saída e renderiza a composição ativa: mp4 (H.264 com som, o padrão; depois chame check_video), prores (MOV para edição), webm, gif, png (uma pasta com um PNG por quadro) ou lottie (JSON vetorial; avisa o que fica de fora).",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["out"], "properties": {
                "out": text("o arquivo (ou a pasta, para png), dentro da pasta de trabalho"),
                "format": { "type": "string", "enum": ExportFormat::NAMES },
                "comp": text("a composição (padrão a ativa)") } } }),
        json!({ "name": "brand", "title": "Marca",
            "description": "Guarda a marca na pasta de trabalho (marca.json): cores (#rrggbb, a principal primeiro), fonte (de list_fonts) e logo (uma imagem da pasta). lower_third e logo_reveal a usam quando o pedido não diz. Sem argumentos, devolve a marca guardada.",
            "inputSchema": { "type": "object", "additionalProperties": false, "properties": {
                "colors": { "type": "array", "items": { "type": "string" } }, "font": text("família da fonte"), "logo": text("imagem do logo, dentro da pasta de trabalho") } } }),
        json!({ "name": "lower_third", "title": "Terço inferior",
            "description": "Numa chamada, um projeto novo do modelo lower-third do motor (substitui o projeto aberto): nome, linha de baixo e barra na cor da marca; com over, sobre um vídeo ou foto da pasta.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["name"], "properties": {
                "name": text("o nome, em cima"), "title": text("a linha de baixo"), "color": text("cor da barra, #rrggbb (padrão a da marca)"),
                "over": text("vídeo ou foto por baixo, dentro da pasta de trabalho") } } }),
        json!({ "name": "logo_reveal", "title": "Revelação de logo",
            "description": "Numa chamada, um projeto novo do modelo logo-reveal do motor (substitui o projeto aberto): o nome da marca e o logo (a forma na cor da marca, ou a imagem do logo, que segue a animação da forma); com over, sobre um vídeo ou foto.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["name"], "properties": {
                "name": text("o nome da marca"), "color": text("cor do logo, #rrggbb (padrão a da marca)"),
                "logo": text("imagem do logo, dentro da pasta de trabalho (padrão a da marca)"), "over": text("vídeo ou foto por baixo") } } }),
        json!({ "name": "storyboard", "title": "Storyboard",
            "description": "Numa chamada, várias cenas em ordem: cada uma é um título (texto entrando, efeito) sobre uma cor ou uma foto da pasta, numa composição própria (Cena 1, Cena 2…), e a composição Storyboard as junta com uma fusão curta. Depois renderize com export.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["scenes"], "properties": {
                "scenes": { "type": "array", "minItems": 1, "items": { "type": "object", "additionalProperties": false, "required": ["text"], "properties": {
                    "text": text("as palavras da cena"), "subtitle": text("a linha de baixo"),
                    "background": text("cor: #rrggbb ou azul, preto, branco… (padrão preto)"),
                    "photo": text("foto ou vídeo por baixo, dentro da pasta de trabalho: inteira, sem cortar nem esticar; a cor aparece onde ela não chega"),
                    "entry": { "type": "string", "enum": ["esquerda", "direita", "baixo", "fade"] }, "effect": text("efeito nas palavras, ex. Glow"),
                    "seconds": { "type": "number", "description": "duração da cena, com a fusão (padrão 3)" } } } },
                "width": { "type": "integer" }, "height": { "type": "integer" }, "fps": { "type": "integer" },
                "transition": { "type": "number", "description": "segundos de cada fusão, de 0 (corte) a 2 (padrão 0,5)" } } } }),
        json!({ "name": "title", "title": "Vídeo de título",
            "description": "Numa chamada (um undo): composição nova Título, fundo, título entrando com easy ease, efeito nele e subtítulo aparecendo em 1,5 s.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["text"], "properties": {
                "text": text("o título"), "subtitle": text("a linha de baixo"), "background": text("cor: #rrggbb ou azul, preto, branco…"),
                "entry": { "type": "string", "enum": ["esquerda", "direita", "baixo", "fade"] }, "effect": text("efeito no título, ex. Glow"),
                "width": { "type": "integer" }, "height": { "type": "integer" }, "fps": { "type": "integer" }, "seconds": { "type": "number" } } } }),
        json!({ "name": "make_video", "title": "Vídeo a partir de um pedido",
            "description": "O pedido inteiro numa chamada: o modelo local edita um projeto novo com as ferramentas do motor, renderiza, confere com check_video e devolve os arquivos. Roda sem rede.",
            "inputSchema": { "type": "object", "additionalProperties": false, "required": ["brief"], "properties": {
                "brief": text("o pedido, como a pessoa disse"),
                "out": text("o MP4 (padrão video.mp4 na pasta de trabalho)"),
                "seconds": { "type": "number" }, "width": { "type": "integer" }, "height": { "type": "integer" } } } }),
    ]
}

/// The prompts any MCP client lists.
fn prompts() -> Vec<Value> {
    let arg = |name: &str, description: &str, required: bool| json!({ "name": name, "description": description, "required": required });
    vec![
        json!({ "name": "projetor_vintage", "title": "Galeria de projetor vintage",
            "description": "Uma pasta de fotos vira o vídeo de uma sessão de slides num projetor de carrossel antigo.",
            "arguments": [ arg("pasta", "a pasta das fotos", true), arg("estilo", "quente, desbotado ou prata", false), arg("segundos", "segundos de cada slide", false) ] }),
        json!({ "name": "ajustar_estilo", "title": "Ajustar o estilo da galeria",
            "description": "Muda a cor da galeria aberta sem refazer o resto.",
            "arguments": [ arg("estilo", "quente, desbotado ou prata", true) ] }),
        json!({ "name": "trocar_trilha", "title": "Trocar a trilha",
            "description": "Põe outra música sob o projetor, abaixo do clack.",
            "arguments": [ arg("arquivo", "o arquivo de áudio, dentro da pasta de trabalho", true) ] }),
        json!({ "name": "terco_inferior", "title": "Terço inferior",
            "description": "O nome e a função de quem fala, na barra de baixo, na cor da marca.",
            "arguments": [ arg("nome", "o nome", true), arg("funcao", "a linha de baixo", false), arg("video", "vídeo por baixo, na pasta de trabalho", false) ] }),
        json!({ "name": "abertura_de_canal", "title": "Abertura de canal",
            "description": "A vinheta de abertura de um canal: o logo se revela com o nome, nas cores da marca, e sai em MP4.",
            "arguments": [ arg("canal", "o nome do canal", true), arg("cor", "a cor principal, #rrggbb", false) ] }),
        json!({ "name": "slideshow", "title": "Apresentação de fotos",
            "description": "Uma pasta de fotos vira uma apresentação com legenda em cada foto.",
            "arguments": [ arg("pasta", "a pasta das fotos", true), arg("legendas", "CSV foto,legenda na pasta de trabalho", false) ] }),
    ]
}

/// The text of prompt `name` with `args`.
pub fn prompt_text(name: &str, args: &Value) -> Option<String> {
    let get =
        |key: &str, default: &str| args[key].as_str().filter(|s| !s.is_empty()).unwrap_or(default).to_owned();
    Some(match name {
        "projetor_vintage" => format!(
            "Monte a galeria de projetor de slides vintage com as fotos de {pasta}: chame projector_gallery com folder \"{pasta}\", style \"{estilo}\" e seconds {segundos}. \
             Confira com render_preview (times: o meio de dois slides e o início de uma troca). Depois renderize com export e confira com check_video antes de dizer que está pronto.",
            pasta = get("pasta", "fotos"),
            estilo = get("estilo", "quente"),
            segundos = get("segundos", "5"),
        ),
        "ajustar_estilo" => format!(
            "Mude o estilo da galeria aberta para {} com projector_style, sem refazer o resto. Confira com render_preview no meio de um slide.",
            get("estilo", "desbotado")
        ),
        "trocar_trilha" => format!(
            "Troque a trilha da galeria aberta por {arquivo}: importe com command_run file.import, ponha na composição Projetor com layer.addItem em time 0, \
             abaixe com set_property audio/levels [-12, -12] e apague a trilha anterior (não o som do projetor, projetor.wav) com command_run edit.clear. \
             Confira o projeto com get_comp.",
            arquivo = get("arquivo", "trilha.mp3")
        ),
        "terco_inferior" => format!(
            "Faça um terço inferior com lower_third: name \"{nome}\", title \"{funcao}\"{video}. \
             Confira com render_preview (times: 1, 3, 5) que o nome e a linha aparecem inteiros. Depois export {{out: \"terco.mp4\"}} e check_video.",
            nome = get("nome", "Nome"),
            funcao = get("funcao", ""),
            video = args["video"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(|v| format!(", over \"{v}\""))
                .unwrap_or_default(),
        ),
        "abertura_de_canal" => format!(
            "Faça a abertura do canal {canal}: {marca}chame logo_reveal com name \"{canal}\". Confira com render_preview (times: 0.5, 2.5, 4.5), \
             depois export {{out: \"abertura.mp4\"}} e check_video antes de dizer que está pronto.",
            canal = get("canal", "Canal"),
            marca = args["cor"]
                .as_str()
                .filter(|c| !c.is_empty())
                .map(|c| format!("guarde a cor com brand {{colors: [\"{c}\"]}}, então "))
                .unwrap_or_default(),
        ),
        "slideshow" => format!(
            "Faça uma apresentação das fotos de {pasta}: projector_gallery com folder \"{pasta}\"{legendas}, style \"quente\" e seconds 4. \
             Confira com render_preview no meio de dois slides. Depois export {{out: \"apresentacao.mp4\"}} e check_video.",
            pasta = get("pasta", "fotos"),
            legendas = args["legendas"]
                .as_str()
                .filter(|v| !v.is_empty())
                .map(|v| format!(", captions \"{v}\""))
                .unwrap_or_default(),
        ),
        _ => return None,
    })
}

fn rpc_error(code: i64, message: impl Into<String>) -> Value {
    json!({ "code": code, "message": message.into() })
}

impl Server {
    /// Starts the engine session.
    pub fn start(options: ServerOptions) -> Result<Self, EngineError> {
        let start = Start {
            autosave: options.autosave,
            allow_scripts: options.allow_scripts,
            gpu: options.gpu,
            window: options.window,
        };
        let mut session = Session::start_with(&options.engine, &options.workdir, start)?;
        if let Some(project) = &options.project
            && project.exists()
        {
            session.open(project)?;
        }
        let engine_tools = session.tools()?;
        Ok(Self { options, session, engine_tools, last_preview: None })
    }

    /// The engine's session, as tests and the library use it.
    pub fn session(&mut self) -> &mut Session {
        &mut self.session
    }

    /// Every tool: the engine's and this crate's.
    pub fn tools(&self) -> Vec<Value> {
        self.engine_tools.iter().cloned().chain(own_tools()).collect()
    }

    /// Serves `input` and `output` until `input` closes. The input is read on a thread of its
    /// own, so a long render keeps hearing the client: its `notifications/cancelled` stops the
    /// render, and the other requests that came meanwhile are answered after it.
    pub fn serve(
        &mut self,
        input: impl BufRead + Send + 'static,
        mut output: impl Write,
    ) -> std::io::Result<()> {
        let (send, inbox) = channel();
        std::thread::spawn(move || {
            for line in input.lines().map_while(Result::ok) {
                if send.send(line).is_err() {
                    return;
                }
            }
        });
        let mut waiting = VecDeque::new();
        loop {
            let line = match waiting.pop_front() {
                Some(line) => line,
                None => match inbox.recv() {
                    Ok(line) => line,
                    Err(_) => return Ok(()),
                },
            };
            if line.trim().is_empty() {
                continue;
            }
            if let Some(answer) = self.handle_line_watching(&line, &inbox, &mut waiting, &mut output)? {
                writeln!(output, "{answer}")?;
                output.flush()?;
            }
        }
    }

    /// The answer to one JSON-RPC line; `None` for a notification.
    pub fn handle_line(&mut self, line: &str) -> Option<Value> {
        let (_send, inbox) = channel();
        self.handle_line_watching(line, &inbox, &mut VecDeque::new(), &mut std::io::sink()).ok().flatten()
    }

    /// [`Self::handle_line`] for a line of [`Self::serve`]: a `tools/call` reports progress to
    /// `output` when it carries `_meta.progressToken`, and stops when `inbox` brings its
    /// `notifications/cancelled` (no answer is sent then, as MCP says); every other line that
    /// comes meanwhile goes to `waiting`.
    fn handle_line_watching(
        &mut self,
        line: &str,
        inbox: &Receiver<String>,
        waiting: &mut VecDeque<String>,
        output: &mut impl Write,
    ) -> std::io::Result<Option<Value>> {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Ok(Some(
                json!({ "jsonrpc": "2.0", "id": null, "error": rpc_error(-32700, "JSON inválido") }),
            ));
        };
        let Some(id) = message.get("id").cloned() else { return Ok(None) };
        let method = message["method"].as_str().unwrap_or_default();
        let params = message.get("params").cloned().unwrap_or(json!({}));
        let result = if method == "tools/call" {
            let token = params["_meta"]["progressToken"].clone();
            let cancelled = Cell::new(false);
            let mut written: std::io::Result<()> = Ok(());
            let mut ask = || {
                while let Ok(line) = inbox.try_recv() {
                    let note = serde_json::from_str::<Value>(&line).unwrap_or(Value::Null);
                    if note["method"] == "notifications/cancelled" && note["params"]["requestId"] == id {
                        cancelled.set(true);
                    } else {
                        waiting.push_back(line);
                    }
                }
                cancelled.get()
            };
            let mut tell = |advance: &Advance| {
                if (token.is_string() || token.is_number()) && written.is_ok() {
                    let note = json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": {
                        "progressToken": token, "progress": advance.progress, "total": advance.total, "message": advance.message } });
                    written = writeln!(output, "{note}").and_then(|()| output.flush());
                }
            };
            let mut watch = Watch { cancelled: &mut ask, advance: &mut tell };
            let name = params["name"].as_str().unwrap_or_default();
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            let reply = self.call_tool_watching(name, &args, Some(&mut watch));
            written?;
            if cancelled.get() {
                return Ok(None);
            }
            reply.map(|r| r.to_result()).map_err(|e| rpc_error(-32603, e.to_string()))
        } else {
            self.handle(method, &params)
        };
        Ok(Some(match result {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
            Err(error) => json!({ "jsonrpc": "2.0", "id": id, "error": error }),
        }))
    }

    fn handle(&mut self, method: &str, params: &Value) -> Result<Value, Value> {
        match method {
            "initialize" => Ok(json!({
                "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                "capabilities": { "tools": { "listChanged": false }, "prompts": { "listChanged": false }, "resources": { "listChanged": false, "subscribe": false } },
                "serverInfo": { "name": "ravenrs-effects", "title": "RavenRS Effects", "version": env!("CARGO_PKG_VERSION") },
                "instructions": format!(
                    "{}\n\nRavenRS: os arquivos só podem estar em {} (agent_folders). Leia ravenrs-effects://receitas antes de começar. Para fotos, projector_gallery monta a galeria vintage; check_video confere o arquivo final.",
                    self.session.instructions(), self.options.workdir.display()
                ),
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": self.tools() })),
            "tools/call" => {
                let name = params["name"].as_str().unwrap_or_default();
                let args = params.get("arguments").cloned().unwrap_or(json!({}));
                let reply = self.call_tool(name, &args).map_err(|e| rpc_error(-32603, e.to_string()))?;
                Ok(reply.to_result())
            }
            "prompts/list" => Ok(json!({ "prompts": prompts() })),
            "prompts/get" => {
                let name = params["name"].as_str().unwrap_or_default();
                let text = prompt_text(name, &params["arguments"])
                    .ok_or_else(|| rpc_error(-32602, format!("prompt desconhecido: {name}")))?;
                Ok(
                    json!({ "description": name, "messages": [ { "role": "user", "content": { "type": "text", "text": text } } ] }),
                )
            }
            "resources/list" => Ok(json!({ "resources": [
                { "uri": "ravenrs-effects://receitas", "name": "receitas", "title": "Receitas e armadilhas do motor", "mimeType": "text/markdown" },
                { "uri": "ravenrs-effects://projeto", "name": "projeto", "title": "O projeto aberto", "mimeType": "application/json" },
                { "uri": "ravenrs-effects://previa", "name": "previa", "title": "A última prévia renderizada", "mimeType": "image/png" },
                { "uri": "ravenrs-effects://efeitos", "name": "efeitos", "title": "Os efeitos do motor, com os parâmetros", "mimeType": "application/json" },
                { "uri": "ravenrs-effects://comandos", "name": "comandos", "title": "Os comandos do motor, com os parâmetros", "mimeType": "application/json" },
            ] })),
            "resources/read" => {
                let uri = params["uri"].as_str().unwrap_or_default();
                let contents = match uri {
                    "ravenrs-effects://receitas" => {
                        json!({ "uri": uri, "mimeType": "text/markdown", "text": RECIPES })
                    }
                    "ravenrs-effects://projeto" => {
                        let doc = self
                            .session
                            .call("doc_inspect", json!({}))
                            .map_err(|e| rpc_error(-32603, e.to_string()))?;
                        json!({ "uri": uri, "mimeType": "application/json", "text": doc.text() })
                    }
                    "ravenrs-effects://previa" => match &self.last_preview {
                        Some((data, mime)) => json!({ "uri": uri, "mimeType": mime, "blob": data }),
                        None => {
                            return Err(rpc_error(
                                -32002,
                                "ainda não há prévia: chame render_preview ou render_frame",
                            ));
                        }
                    },
                    "ravenrs-effects://efeitos" | "ravenrs-effects://comandos" => {
                        let tool = if uri.ends_with("efeitos") { "list_effects" } else { "command_list" };
                        let list = self
                            .session
                            .call(tool, json!({}))
                            .and_then(Reply::ok)
                            .map_err(|e| rpc_error(-32603, e.to_string()))?;
                        json!({ "uri": uri, "mimeType": "application/json", "text": list.text() })
                    }
                    _ => return Err(rpc_error(-32002, format!("recurso desconhecido: {uri}"))),
                };
                Ok(json!({ "contents": [contents] }))
            }
            _ => Err(rpc_error(-32601, format!("método desconhecido: {method}"))),
        }
    }

    /// A path of an argument, made absolute inside the working folder, or refused.
    fn path_arg(&self, args: &Value, key: &str) -> Result<PathBuf, String> {
        let raw = args[key].as_str().filter(|s| !s.is_empty()).ok_or_else(|| format!("falta {key}"))?;
        let path = Path::new(raw);
        let path = if path.is_absolute() { path.to_path_buf() } else { self.session.workdir().join(path) };
        if engine::inside(self.session.workdir(), &path) {
            Ok(path)
        } else {
            Err(format!(
                "{} está fora da pasta de trabalho {}: o motor só lê e grava lá dentro",
                path.display(),
                self.session.workdir().display()
            ))
        }
    }

    /// Calls a tool: this crate's, or the engine's as it is.
    pub fn call_tool(&mut self, name: &str, args: &Value) -> Result<Reply, EngineError> {
        self.call_tool_watching(name, args, None)
    }

    /// [`Self::call_tool`] with a [`Watch`]: the renders inside it (`export`, the gallery with
    /// `out`, the engine's own `renderQueue.render`) report progress and can be cancelled.
    pub fn call_tool_watching(
        &mut self,
        name: &str,
        args: &Value,
        mut watch: Option<&mut Watch<'_>>,
    ) -> Result<Reply, EngineError> {
        let own = |result: Result<Value, String>| match result {
            Ok(value) => Reply::text_reply(value.to_string(), false),
            Err(why) => Reply::text_reply(why, true),
        };
        Ok(match name {
            "run_script" if !self.options.allow_scripts => Reply::text_reply(SCRIPTS_OFF.to_owned(), true),
            "projector_gallery" => own(self.projector_gallery(args, watch)),
            "projector_style" => own(match args["style"].as_str().and_then(Style::parse) {
                Some(style) => projector::set_style(&mut self.session, style)
                    .map(|()| json!({ "style": style.name() }))
                    .map_err(|e| e.to_string()),
                None => Err("style: quente, desbotado ou prata".into()),
            }),
            "projector_burn" => own((|| {
                let count = projector::slide_layers(&mut self.session).map_err(|e| e.to_string())?.len();
                let slide = args["slide"].as_u64().map_or(count, |n| n as usize);
                projector::burn(&mut self.session, slide)
                    .map(|()| json!({ "burns": slide }))
                    .map_err(|e| e.to_string())
            })()),
            "check_video" => match self.path_arg(args, "path") {
                Ok(path) => {
                    let (_, sheet, _) = pipeline::files_of(&path);
                    let workdir = self.session.workdir().to_path_buf();
                    let named = |name: &str| match &args[if name == "sub-bass" { "sub_bass" } else { name }] {
                        Value::String(text) => Some(text.clone()),
                        Value::Number(number) => Some(number.to_string()),
                        _ => None,
                    };
                    let checked =
                        Limits::read(&named, args["silent"].as_bool().unwrap_or(false)).and_then(|limits| {
                            let (facts, layout) =
                                pipeline::check_video(&self.options.engine, &workdir, &path, &sheet)?;
                            Ok((facts, layout, pipeline::judge_video(&workdir, &path, &limits)?))
                        });
                    match checked {
                        Ok((facts, layout, quality)) => {
                            let png = std::fs::read(&sheet).unwrap_or_default();
                            let data = engine::encode_base64(&png);
                            self.last_preview = Some((data.clone(), "image/png".into()));
                            let failed: Vec<&str> =
                                quality.failed().iter().map(|v| v.said.as_str()).collect();
                            Reply {
                                content: vec![
                                    json!({ "type": "text", "text": json!({ "facts": facts, "sheet": sheet, "layout": layout, "quality": quality, "failed": failed }).to_string() }),
                                    json!({ "type": "image", "data": data, "mimeType": "image/png" }),
                                ],
                                is_error: !quality.ok,
                            }
                        }
                        Err(why) => Reply::text_reply(why, true),
                    }
                }
                Err(why) => Reply::text_reply(why, true),
            },
            "export" => own((|| {
                let out = self.path_arg(args, "out")?;
                let format = match args["format"].as_str() {
                    Some(name) => ExportFormat::parse(name)
                        .ok_or_else(|| format!("format: {}", ExportFormat::NAMES.join(", ")))?,
                    None => ExportFormat::Mp4,
                };
                self.session.save(&out.with_extension("ecproj")).map_err(|e| e.to_string())?;
                if format != ExportFormat::Mp4 {
                    return pieces::export(&mut self.session, format, args["comp"].as_str(), &out, watch)
                        .map(|done| json!({ "out": out, "format": args["format"], "engine": done }))
                        .map_err(|e| e.to_string());
                }
                self.session
                    .render_mp4_watching(args["comp"].as_str(), &out, watch)
                    .map_err(|e| e.to_string())
            })()),
            "make_video" => own(self.make_video(args)),
            "brand" => own(self.brand(args)),
            "lower_third" => own((|| {
                let brand = Brand::load(self.session.workdir())?;
                let piece = LowerThird {
                    name: args["name"].as_str().unwrap_or_default().to_owned(),
                    title: args["title"].as_str().map(str::to_owned),
                    color: args["color"].as_str().map(str::to_owned),
                    over: if args["over"].is_string() { Some(self.path_arg(args, "over")?) } else { None },
                };
                pieces::lower_third(&mut self.session, &piece, brand.as_ref()).map_err(|e| e.to_string())
            })()),
            "logo_reveal" => own((|| {
                let brand = Brand::load(self.session.workdir())?;
                let piece = LogoReveal {
                    name: args["name"].as_str().unwrap_or_default().to_owned(),
                    color: args["color"].as_str().map(str::to_owned),
                    logo: if args["logo"].is_string() { Some(self.path_arg(args, "logo")?) } else { None },
                    over: if args["over"].is_string() { Some(self.path_arg(args, "over")?) } else { None },
                };
                pieces::logo_reveal(&mut self.session, &piece, brand.as_ref()).map_err(|e| e.to_string())
            })()),
            "storyboard" => own((|| {
                let board = storyboard::from_json(args, &|p| self.path_arg(&json!({ "photo": p }), "photo"))?;
                storyboard::build(&mut self.session, &board).map_err(|e| e.to_string())
            })()),
            "title" => own({
                let card = TitleCard {
                    title: args["text"].as_str().unwrap_or_default().to_owned(),
                    subtitle: args["subtitle"].as_str().map(str::to_owned),
                    background: args["background"].as_str().unwrap_or("azul").to_owned(),
                    entry: Entry::parse(args["entry"].as_str().unwrap_or("esquerda")),
                    effect: args["effect"].as_str().map(str::to_owned),
                    comp: (
                        args["width"].as_u64().unwrap_or(1280) as u32,
                        args["height"].as_u64().unwrap_or(720) as u32,
                        args["fps"].as_u64().unwrap_or(30) as u32,
                        args["seconds"].as_f64().unwrap_or(5.0),
                    ),
                };
                templates::title_card(&mut self.session, &card).map_err(|e| e.to_string())
            }),
            _ => {
                let reply = self.session.call_watching(name, args.clone(), watch.take())?;
                if matches!(name, "render_frame" | "render_preview")
                    && let Some(image) = reply.image()
                {
                    self.last_preview = Some(image);
                }
                reply
            }
        })
    }

    fn projector_gallery(&mut self, args: &Value, watch: Option<&mut Watch<'_>>) -> Result<Value, String> {
        let mut options = Options::new(self.path_arg(args, "folder")?);
        if let Some(style) = args["style"].as_str() {
            options.style = Style::parse(style).ok_or("style: quente, desbotado ou prata")?;
        }
        if let Some(seconds) = args["seconds"].as_f64() {
            options.seconds = seconds;
        }
        if let Some(order) = args["order"].as_str() {
            options.order = Order::parse(order).ok_or("order: nome, data ou aleatória")?;
        }
        if let Some(format) = args["format"].as_str() {
            options.format = Format::parse(format).ok_or("format: 16:9, 9:16, 4:5 ou 1:1")?;
        }
        options.burn_last = args["burn_last"].as_bool().unwrap_or(false);
        options.lens = args["lens"].as_bool().unwrap_or(false);
        options.dust = args["dust"].as_bool().unwrap_or(false);
        options.grain = args["grain"].as_bool().unwrap_or(true);
        if let Some(wall) = args["wall"].as_str() {
            options.wall = Wall::parse(wall).ok_or("wall: escuro, parede, tela ou sala-3d")?;
        }
        if args["music"].is_string() {
            options.music = Some(self.path_arg(args, "music")?);
        }
        if args["captions"].is_string() {
            options.captions = Some(self.path_arg(args, "captions")?);
        }
        let gallery = projector::plan(&options, self.session.workdir())?;
        projector::build(&mut self.session, &gallery, &options).map_err(|e| e.to_string())?;
        let comp = projector::output_comp(&mut self.session).map_err(|e| e.to_string())?;
        let mut said = json!({ "comp": comp, "slides": gallery.slides.len(), "seconds": gallery.length,
            "changes": gallery.slides.iter().map(|s| s.change).collect::<Vec<_>>() });
        if args["out"].is_string() {
            let out = self.path_arg(args, "out")?;
            self.session.save(&out.with_extension("ecproj")).map_err(|e| e.to_string())?;
            self.session.render_mp4_watching(Some(comp), &out, watch).map_err(|e| e.to_string())?;
            said["out"] = json!(out);
        }
        Ok(said)
    }

    fn brand(&mut self, args: &Value) -> Result<Value, String> {
        let workdir = self.session.workdir().to_path_buf();
        let given = ["colors", "font", "logo"].iter().any(|k| !args[*k].is_null());
        if !given {
            return Ok(json!({ "brand": Brand::load(&workdir)? }));
        }
        let mut brand = Brand::load(&workdir)?.unwrap_or_default();
        if let Some(colors) = args["colors"].as_array() {
            brand.colors = colors.iter().filter_map(Value::as_str).map(str::to_owned).collect();
        }
        if let Some(font) = args["font"].as_str() {
            brand.font = Some(font.to_owned());
        }
        if args["logo"].is_string() {
            // Kept relative to the folder, so the folder can move.
            let logo = self.path_arg(args, "logo")?;
            brand.logo = Some(logo.strip_prefix(&workdir).map(Path::to_path_buf).unwrap_or(logo));
        }
        let file = brand.save(&workdir)?;
        Ok(json!({ "brand": brand, "file": file }))
    }

    fn make_video(&mut self, args: &Value) -> Result<Value, String> {
        let brief = args["brief"].as_str().filter(|b| !b.trim().is_empty()).ok_or("falta brief")?.to_owned();
        let out = match args["out"].as_str() {
            Some(_) => self.path_arg(args, "out")?,
            None => self.session.workdir().join("video.mp4"),
        };
        let request = VideoRequest {
            brief,
            out,
            size: (
                args["width"].as_u64().unwrap_or(1280) as u32,
                args["height"].as_u64().unwrap_or(720) as u32,
            ),
            fps: 30,
            seconds: args["seconds"].as_f64().unwrap_or(5.0),
            lottie: false,
        };
        let mut agent = Agent::new(Brain::Local { model: None }).engine(self.options.engine.clone());
        let workdir = self.session.workdir().to_path_buf();
        let made = pipeline::make_video(
            &mut agent,
            &self.options.engine,
            &workdir,
            &request,
            &Cancel::new(),
            &mut |_| {},
        )
        .map_err(|e| e.to_string())?;
        self.session.open(&made.project).map_err(|e| e.to_string())?;
        serde_json::to_value(&made).map_err(|e| e.to_string())
    }
}
