# Raven Pennyworth for sessions of AI

A session of AI (Claude Code, Codex) uses Raven Pennyworth the way a person does: it asks for a build,
waits, finds out why it failed and fixes the cause. What makes it cheap and right is reading
little: the **summary** of a build, which says what failed in a few hundred tokens, instead of the
whole log, which can be thousands. This guide says what Raven Pennyworth gives a session and how a
session should use it (#941).

## What there is

| Piece | What it does | Where |
|---|---|---|
| The summary of a build | status, cause, commit, duration; the stage and the step that failed with their last 30 lines, with no noise (`Compiling …`, `test … ok`, codes of color); the tests that failed with their message; the diagnostics of `cargo` with file and line, each once; what the build kept. Never over 8 KB; what the build measured, when the pipeline keeps it (`metrics = true`) | `GET /api/ci/build/summary?job=&number=[&format=md]`, `rpw resumo JOB [NUMERO] [--format json]` |
| The MCP server | 22 tools over standard input: read, act, check pipelines, take evidence, see the machines | `rpw mcp` |
| The fleet | what runs on each machine, what waits and why, and the other servers this one reads, in one answer (#1215) | `GET /api/ci/fleet`, `rpw machines [--json]`, the tools `overview`, `machines` and `machine` |
| The schema of the pipeline | the JSON Schema of `.rpw.toml`, made from the same lists of fields the reader takes | `rpw esquema`, the tool `esquema_pipeline` |
| Checking a file | the errors of a `.rpw.toml`, a `Jenkinsfile` or an `azure-pipelines.yml` with their lines, and the steps no plugin of Raven Pennyworth offers, with no server | `rpw validar ARQUIVO [--format json]`, the tool `validar_pipeline` |
| Evidence | the artifacts, `log.txt` and `resumo.md` of a build, in a folder, for a pull request | `rpw evidencia JOB NUMERO PASTA`, the tool `evidencia` |
| Exit codes and errors in JSON | a script tells a failed build from a server that did not answer | every remote command |
| Other servers | the jobs, builds, logs and history of each server this one reads (`remote_servers`), passed on with the key of a reader it keeps; only reading (#1370) | `GET /api/ci/remote?server=&path=`, `servidor` in the tools |
| Warnings | the builds that broke since a session was last told, with the stage, the step and the last lines; the hook of the plugin tells them before each message (#1370) | `rpw avisos [--hook]` |
| The skill, the MCP and the hook | how a session should work, `rpw mcp` and the hook of warnings, in the plugin `raven-pennyworth` of the repository's marketplace | `plugins/raven-pennyworth` |

## Installing

```bash
claude plugin marketplace add alexkads/RavenRS
claude plugin install raven-pennyworth@ravenrs
echo "$CHAVE" | rpw ia instalar --chave -
```

- **The plugin** (scope of the user, so every project sees it) brings the skill, `rpw mcp` and
  the hook of warnings. Its MCP has no `RPW_SERVIDOR`: it finds the server of this computer, the
  one the installed service listens on (`src/app.rs`). It calls `rpw` by the `PATH`; the
  installer puts it in `~/.local/bin` (Windows: `%LOCALAPPDATA%\Programs\rpw`). A desktop app
  of Claude that does not see that folder in its `PATH` shows the server `rpw` as failed in
  `/mcp`: open the app from a terminal once, or put the folder in the `PATH` of the session
  (`launchctl config user path` on macOS).
- `ia instalar` saves the key in `~/.rpw/chave-do-servidor` (only its owner reads it); the key
  never goes to the configuration of Claude Code. With the plugin installed it registers no MCP of
  its own, so the tools are not listed twice, and says how to take an older registration out
  (`claude mcp remove rpw --scope user`, or `--scope local` in the folder of a project). With no
  plugin, or with `--servidor` of another server, or with `--forcar-mcp`, it registers `rpw mcp`
  with `RPW_SERVIDOR` (`claude mcp add --scope user`). With `--so-mostrar` it only prints what it
  would do and the JSON for another client.
- The key is one of a program: `POST /api/auth/keys`. A key of the role **Leitores** reads
  everything and acts on nothing: `rodar`, `cancelar` and `repetir` are not listed for it, and
  the server refuses them anyway. A key of **Executores** runs builds.
- `rpw ia` prints the whole of this in one page, for a session that has only the command line.

## Other servers and warnings (#1370)

A house with two servers (the Mac and the fedora) is seen from one. The server of this computer
lists the other in `[[remote_servers]]` with a credential that holds the key of a **reader**
there, made on that server's machine with `rpw usuario chave NOME` (a user of Leitores; the key
shows once: pipe it into `rpw credencial criar NOME --tipo token`; `rpw usuario revogar-chave`
ends it, [Operations](operations.md#who-may-do-what)); it passes readings on to it (`GET /api/ci/remote?server=NOME&path=/api/ci/...`, only the
paths of jobs, queue, builds, a build, its summary and log, history, occupancy, placement and a
machine). The MCP reads through it: `resumo_geral` brings `outros_servidores`, and `build`, `log`,
`historico` and `placement` take `servidor`. Nothing acts on the other server this way: `explicar`
with `servidor` is refused, and `rodar` has no `servidor`.

`rpw avisos` says the builds that broke (`failed`, `timed_out`, `interrupted`), the last of each
job, on this server and on each it reads, since the session was last told. The plugin runs
`rpw avisos --hook` on `UserPromptSubmit`: it reads the `session_id` of the event, keeps the
moment in `~/.rpw/avisos/<sessão>` and answers `additionalContext` with the job, the number, the
server, the stage, the step and the last six lines of the first three failures. A session told for
the first time sees the last 12 hours (`--horas`). A job whose newer build passed warns no more. A
server down, or no key, makes the hook say nothing and end with 0: it never holds a message.

## Found on the local network

`rpw servir` listening where the network reaches it (`--endereco 0.0.0.0:8090`, or an address of
the network) says itself by mDNS, as a printer does: the service `_rpw._tcp`, with the name of the
machine, the port and its version.
A server that keeps its loopback for a proxy, as the Mac does for the `tailscale serve` that holds
the 8090 of its address on the tailnet, opens a second port for the network beside it:
`--endereco 127.0.0.1:8090 --endereco-rede 0.0.0.0:8091` (#1380). Both are one server, with one
memory of who signed in, and the one said by mDNS is the port for the network. It goes through the responder of the system (`dns-sd` on
macOS, `avahi-publish-service` on Linux), which owns the names of the machine; with none, through
one of its own whose address records are `rpw-<máquina>.local`, never the machine's name, which
the system would defend by renaming itself. A server on `127.0.0.1` is of its computer alone and
says nothing; `--sem-anuncio` says nothing anyway.

`rpw descobrir [--segundos 3] [--format json]` lists who answered. The MCP and every command look
on the network only when nothing else says the server: `--servidor`, `RPW_SERVIDOR`, the service
installed on the computer, then the network for 1.5 s (`RPW_SEM_DESCOBERTA=1` skips it), then
`127.0.0.1:8080`. Being found gives no right: every route but `/health` and the panel's files
still asks for a key. Outside the house, the Tailscale still finds the machines (#1215).

## The tools of `rpw mcp`

| Tool | Takes | Gives |
|---|---|---|
| `resumo_geral` | `servidor` | every job with what it is for (`description`) and its last build with its `objective`, and the queue; in `outros_servidores`, the same of each server this one reads. With `servidor`, only that one's |
| `build` | `job`, `numero` (the last when not said), `servidor` | the summary, with the machine it runs or ran on and its load (`machine`), or why it still waits (`waiting`) |
| `log` | `job`, `numero`, `passo`, `depois`, `limite` (100, at most 400), `servidor` | the last lines of one step, or those after a line, `next_after`, and the machine |
| `fila_e_agentes` | | the queue with why each build waits, and the agents |
| `historico` | `limite`, `servidor` | the last builds of every job |
| `overview` | | the fleet: the builds of each machine with their objective, stage and what they do now, the queue with the reasons, and the other servers. It answers with one of them down, saying which |
| `machines` | | each machine: idle or not and why, its load, memory, executors and version |
| `machine` | `name` | one of them, with its last hour in parts of five minutes |
| `placement` | `job`, `numero` | where a build goes or went, the end on each machine, the ones ruled out and why, and who decided (#1216) |
| `rodar` | `job`, `parametros`, `objetivo` (recommended), `prioridade`, `on`, `placement`, `esperar`, `prazo_s` | the number, or, with `esperar`, the summary when the build ends |
| `cancelar`, `repetir` | `job`, `numero` | what the server did |
| `pause`, `off`, `maintenance`, `resume` | `name`, and `minutes` for a pause, `reason`, `cancel_running` | how the machine is now; only with the key of an administrator, and only when the person asked (#1217) |
| `validar_pipeline` | `texto`, `arquivo` | `{formato, valido, erros: [{linha, mensagem}]}` |
| `converter_jenkinsfile` | `texto` | the TOML and the notes of what did not convert, with the line |
| `converter_azure_pipelines` | `arquivo`, `branch`, `ajustes` | the same of an `azure-pipelines.yml`, with its templates read beside it ([guide](migrating-from-azure-pipelines.md)) |
| `esquema_pipeline` | | the JSON Schema |
| `evidencia` | `job`, `numero`, `pasta`, `pr` | the paths of what it wrote; with `pr`, the URL of the comment with the `resumo.md` on that pull request, made with the `gh` of the computer (only when the person asked) |

A tool that fails answers `{codigo, saida, mensagem}`, with the codes below.

## How a session should work

1. **Run and wait in one call**: `rodar` with `esperar: true`. On the command line:
   `rpw rodar JOB --objetivo "TEXTO" --esperar > /dev/null` in the background, then
   `rpw resumo JOB --format json`.
   **Always send the objective** (`--objetivo` on the command line, `objetivo` in the MCP's
   `rodar`): what this build is for, in one sentence of up to 200 letters ("confere a correção do
   login"). The panel shows it under the build, and `status` and the summary say it; a longer one
   is refused with 400 and no build is made. With none, the build takes the job's `description`,
   else it says "sem objetivo escrito" (#1214).
2. **Read the summary.** It almost always says enough to fix the cause.
   A build that does not start says why in `waiting`: **do not ask for it again**, and look at
   `overview` to see what the machines are doing.
   Do not send a build to another machine by hand: the server does it, or says where it would end
   sooner, and `placement` says why. `on` is for when the machine is the point of the build.
   When writing a pipeline, declare `requires` if a script hides what it needs, and give the type
   `checkout` to a parameter that is a folder, or the build can never leave that machine.
3. **Open one step** only when it does not: `log` with `passo` (the `failed.step` of the summary)
   and a small `limite`.
4. **Check a pipeline** with `validar_pipeline` before applying it.
5. **Take the evidence** with `evidencia`, and attach `resumo.md` to the pull request.

## What it saves, measured

A build of a crate with three dependencies, 300 tests that pass and 1 that fails, and a warning of
the compiler (`cargo test`, on Raven Pennyworth 0.1.6, 23/11/2026):

| Read | Bytes | Lines | Tokens (about bytes ÷ 4) |
|---|---:|---:|---:|
| the whole log (`rpw log`) | 14,206 | 366 | ~3,550 |
| the summary in JSON (`resumo --format json`, the tool `build`) | 2,793 | 78 | ~700 |
| the summary in Markdown (`resumo`) | 2,150 | 59 | ~540 |

The tail of the summary left out 332 lines of progress and tests that passed, and kept the test
that broke, its `panicked at src/lib.rs:305:32`, the message and the `left`/`right`. The log grows
with the build (a workspace of hundreds of crates writes hundreds of kilobytes); the summary
stays under 8 KB, about 2,000 tokens at most.

The same build, asked of Claude Code (2.1.330) in a session with only the MCP server `rpw`
(`claude -p … --strict-mcp-config`, the tools `rodar`, `build` and `log` allowed): "rode o job
medida, espere e diga por que falhou". It ran the build with `rodar` and `esperar`, read the
summary and answered right in 6 turns: the test `testes::soma_errada`, at `src/lib.rs:305`,
expects 5 where `soma(2, 2)` gives 4, and the unused `sobra` makes the 2 warnings. Most of the
tokens of such a session are its own context (the instructions and skills it loads), which the
cache serves; what the build adds to it is the summary.

## Explaining a failure with local AI

Whoever has no session of AI open (a person in the panel, a script) gets the cause in two or three
sentences from the plugin `explain` (#942), written by a model of `ravenrs-ai` that runs on the
machine. Nothing leaves it: the model reads the summary, whose log is already hidden.

```bash
rpw explicar JOB [NUMERO]          # the tool explicar of the MCP does the same
```

- **The model never runs in the server's process.** It takes gigabytes, and the RPM holds the
  server to 256 MB. The plugin hands the summary to the program `rpw-explicador`:
  - in the RPM, through `rpw-explicador.socket`: each request starts an instance of its own
    (`rpw-explicador@.service`), with `MemoryMax=6G`, no network (`PrivateNetwork=yes`) and at
    most 5 minutes, which ends with the answer and gives its memory back;
  - elsewhere (a desktop, a test), as a child of the server, the program `programa`.
- **Minutes, not a request.** On a busy machine the model takes minutes, and the server answers no
  request after one. `POST` waits 45 s at most (`espera_s`), then answers `202 {"estado":
  "explicando"}` and the model goes on in the background; `GET` says the same until it is kept.
  `rpw explicar` and the tool `explicar` ask again until it is there (#1370).
- **Once is enough.** The explanation is kept with the build (`explicacao.md`, of kind
  `explicacao`); asking again gives it back without running the model. `GET
  /api/ci/build/explain?job=&number=` reads it; `POST` makes it (Executores and Administradores).
- **Off from the start.** It needs the subpackage and a model:

  ```bash
  sudo dnf install rpw-explicador-<versão>.rpm
  sudo install -d -o rpw -g rpw /var/lib/rpw-explicador/modelos
  sudo -u rpw rpw-explicador baixar --pasta /var/lib/rpw-explicador/modelos
  rpw plugins ligar explain --servidor http://127.0.0.1:8090
  ```

  With the server running, switch it on through the server (`--servidor`, with a key of
  Administradores in `RPW_TOKEN`) or on the page Plugins of the panel. Without `--servidor`,
  `plugins ligar` writes the folder of data, which a server already running only reads when it
  restarts.

  Off, its route and its tool say how to switch it on.
- **Settings**: `modelo` (`qwen3-1.7b-q4`; any text model of `ravenrs-ai`), `socket`, `programa`,
  `pasta`, `prazo_s`, `espera_s`.

Measured on an Apple M2 Pro with `lfm3-1.7b-q4` (23/11/2026), on the summary of a `cargo test` with
one test broken: 11.2 s, 1.4 GB at the peak, and the answer named the test, `src/lib.rs` at line
305, the values 4 and 5, and what to change. The program has 9.5 MB.

## Exit codes

| Code | Name in JSON | Means |
|---:|---|---|
| 0 | `ok` | done; the build passed |
| 1 | `build_falhou` | the build ended and did not pass (`rodar --esperar`, `esperar`, `log --seguir`, `resumo JOB`); a file with errors (`validar`) |
| 2 | `uso` | the words of the command are wrong |
| 3 | `sem_servidor` | the server did not answer |
| 4 | `sem_permissao` | no key, a key the server refused, or one without the role |
| 5 | `recusado` | the server refused: a job that is not there, a wrong value, a pipeline with an error (`aplicar`) |
| 6 | `local` | a file or the input, on this machine |
| 7 | `instavel` | the build ended unstable: it ran, with a warning |
| 8 | `prazo` | `esperar` ran out of time with a build still running |

**To wait for builds already asked**, `rpw esperar JOB N [N…] [--ultimo] [--prazo 30m]` (and the
MCP tool `esperar`) is the way for scripts and sessions of AI: it does not follow the log, writes a
line each time a build changes, ends with the worst result of the builds (1, then 7, then 0), with 8
when the time runs out first, and asks a server that went quiet again for 30 s before giving 3.
`status JOB N --esperar` is the same. Do not loop over the words of `status`: they are for people.

**An urgent build beside a long one** (#1438): `rodar` with `prioridade` over the one of the builds that run (0 when
not said) goes in beside them, and they run with a smaller share of the CPU meanwhile, unless their pipeline says
`yield = "no"` or `"exclusive"`. The summary of the build that gave says it in `yielded_words` (`cedeu a CPU por 42 s a
site/publicar #2186`) and `yielded` (`total_ms`, `periods`, `how`), and `status JOB N --format json` in `yielded`.

**Where a build is**: in `status JOB N --format json`, `stages[].status` and `stages[].steps[].status` are
`running` from when the step starts to when it ends, and `steps[].started_ms` says when it started. A step the
build left in the middle (cancelled, or its agent gone) is `cancelled`.

With `--format json`, a refusal is `{"codigo": "sem_servidor", "saida": 3, "mensagem": "…"}` on the
standard output.

## Where it comes from

- The summary: `crates/rpw-core/src/summary.rs`; its route in `crates/rpw-core/src/api.rs`.
- The MCP server: `src/mcp.rs`, made as `crates/ravenrs-mcp` is (`rmcp`, standard input).
- The schema: `crates/rpw-plugin-format-toml/src/schema.rs`, checked against the examples of
  the guides in `crates/rpw-plugin-format-toml/tests/schema.rs`.
- `esquema`, `validar` and `ia`: `src/ia.rs`. The exit codes: `Exit` in `src/saida.rs`.
- The explanation: `crates/rpw-plugin-explain` (the plugin, tested with a fake model in
  `tests/explain.rs`) and `crates/rpw-explicador` (the program and its prompt); the units of
  systemd in `pacote/`.
- Tested on the binary against `rpw servir`: `tests/suite/ia.rs` and `tests/suite/remote.rs`.
