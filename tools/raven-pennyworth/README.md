# Raven Pennyworth (RPW)

A CI/CD server of its own, made to do what a small Jenkins does in a fraction of its memory: about
36 MiB for the server and 16 MiB for an agent while a build runs, against 596 MB and 250 MB of the
Jenkins it replaces (see "Feito com RavenRS" below). It builds a repository's branches and pull
requests, takes builds from a schedule, a webhook or the API, runs them on the server or on agents
(other users, other machines, containers, pods), keeps their logs, tests and artifacts, puts the
status on each commit and tells people when something breaks.

Its core holds three things: the queue, the model of jobs and builds, and the register of plugins.
Everything else is a plugin, including the pipeline formats, the steps, git, the providers, the
triggers, the publishers, the notices and the agents. A plugin is compiled in, or is a program of
any language that speaks JSON-RPC. It is built with RavenRS, and its panel is made only of RavenRS
components, on the desktop and in the browser.

The plan and the state of each part are in [#803](https://github.com/alexkads/RavenRS/issues/803).

## Guides

| Guide | For |
|---|---|
| [The pipeline](docs/pipeline.md) | every field of `.rpw.toml`, the steps of each plugin, and the errors it says |
| [Moving from Jenkins](docs/migrating-from-jenkins.md) | what maps to what, `rpw converter`, what has no counterpart, and how to switch with no day without CI |
| [Running and moving from Azure Pipelines](docs/migrating-from-azure-pipelines.md) | running an `azure-pipelines.yml` as it is, without publishing, `rpw azure`, what maps to what, and what has no counterpart |
| [Running the server](docs/operations.md) | installing, the folder of data, roles, the vault and its key, metrics, updating, and what to do when something goes wrong |
| [Build agents](docs/agents.md) | agents on other machines, as other users, in containers and pods, and how they resume a build |
| [Writing a plugin](docs/writing-a-plugin.md) | both kinds of plugin, the manifest, the protocol and the tests |
| [Raven Pennyworth for sessions of AI](docs/ai.md) | the MCP server `rpw mcp`, the summary of a build in a few hundred tokens, the schema of the pipeline, the exit codes, and how a session should work |

## From nothing to a first build

On Fedora, from the RPM (other systems: "Install it" below):

```bash
sudo dnf install https://github.com/alexkads/RavenRS/releases/download/rpw-v0.1.3/rpw-0.1.3-1.fc45.x86_64.rpm
sudo rpw --dados /var/lib/rpw servico estado --sistema
```

The last command says where the panel is and the code of the first access:

```
Primeiro acesso: abra http://127.0.0.1:8090/painel/#codigo=7KQX-M2PD ou use o código 7KQX-M2PD
```

Open it, choose a name and a password, and you are in as the administrator. The code is also in the log
(`journalctl -u rpw`), works once, and is asked for so that nobody else on the network takes a new server. Then
give it a job. A job is a pipeline and its settings; here, one that a person or a program
starts, in a `rpw.toml` applied by an administrator's key:

```toml
[[jobs]]
name = "site"
pipeline = """
[[stages]]
name = "Teste"
steps = ["git --version", "echo ola"]
"""
settings = { triggers = [{ id = "api" }] }
```

```bash
export RPW_SERVIDOR=http://127.0.0.1:8090 RPW_TOKEN=…   # a key: see "From the terminal"
rpw aplicar rpw.toml --servidor $RPW_SERVIDOR
rpw rodar site --esperar
```

`rodar --esperar` follows the log and ends with 0 when the build passed. A real job fetches its
code (`scm`), reads its pipeline from the repository, and starts by a webhook or a schedule: the
sections on GitHub and Azure DevOps below show the whole settings of one.

## How it works

```
rpw (the binary: command line, self-test)
  └─ rpw-core      Ci: register of plugins, model, queue
       ├─ rpw-plugin-api   CiPlugin, the extension points, Host, permissions
       ├─ ravenrs-app           Module, ModuleManifest, plan_modules, EntityInfo
       ├─ ravenrs-flows         a pipeline is a flow; a step is a NodeKind
       ├─ ravenrs-flows-runtime the queue and the runs, in SQLite
       └─ ravenrs-process       external plugins, one process each
```

- **The register** puts the plugins in order with `ravenrs_app::plan_modules`. A plugin that does
  not fit (a version it does not accept, a dependency missing or switched off, a cycle) stays out
  with the reason in words, and the others start. Switching one off stops the plugins that need it
  first, and switching it back on brings them back. Nothing restarts.
- **A plugin** gets a `Host`: its configuration, checked against what it describes; its own folder
  and SQLite database, with its migrations applied once; secrets; and the log. Each service checks
  the permission the plugin declared, and every answer goes to the audit.
- **A pipeline** is read by a plugin's format into a flow of `ravenrs-flows`, where each step is a
  node whose kind a plugin brings and each node carries its stage. A build is a run of that flow.
- **A build** gets a folder of its own, a log kept as it comes with every secret hidden, and its
  variables, which each step finds through its `BuildScope`. Around its steps the core fetches the
  code, runs the `post` steps and the publishers, sends the status of the commit, tells the
  notifiers and removes the folder.
- **The queue** is `ravenrs-flows-runtime`, the same one the Raven Test Studio uses. It has
  priorities, requests that join an equal build still waiting, cancelling (even a build that is
  running), running a build again, and the retention of each job in builds and days.
- **External plugins** start at their first call and stop when idle. A plugin that takes too long
  or dies fails its call and nothing else.

Everything is in `rpw.sqlite` in the folder of data.

## How to use it

```bash
cargo run --manifest-path tools/raven-pennyworth/Cargo.toml -p rpw -- --plugins tools/raven-pennyworth/plugins plugins listar
```

| Command | What it does |
|---|---|
| `rpw plugins listar` | every plugin: version, origin, state (on, off, refused with why) and points |
| `rpw plugins info NOME` | one plugin: dependencies, permissions declared and granted, configuration, memory, audit |
| `rpw plugins ligar NOME` / `desligar NOME` | switches it, and says what else changed. On the folder of data, which a server already running reads only when it restarts; with `--servidor URL` (or `RPW_SERVIDOR`) and a key of Administradores, on the server that is running, at once (`listar` too) |
| `rpw plugins compilar PASTA` | builds a plugin written in Rust with the standard traits (`cargo build --release`, a target of its own removed at the end) and installs it in `plugins/<nome>/`; refuses one that asks for another `rpw-plugin-api` |
| `rpw backup criar [PASTA] [--com-chave]`, `backup ver PASTA`, `backup restaurar PASTA` | the folder of data in a backup, with the server running, and back, with it stopped ([Operations](docs/operations.md#backup-and-restore)) |
| `rpw converter Jenkinsfile [--saida ARQ] [--substituir]` | the `.rpw.toml` of a declarative `Jenkinsfile`, with what was not converted, ignored or converted with a difference in comments at its start, each with its line; exits with 1 when a part was not converted (plugin `format-jenkinsfile`) |
| `rpw azure conferir ARQ [--branch NOME] [--ajustes ARQ]` | says whether an `azure-pipelines.yml` runs whole, and each part that does not, with its line; exits with 1 when one does not (plugin `format-azure-pipelines`) |
| `rpw azure converter ARQ [--branch NOME] [--ajustes ARQ] [--saida ARQ] [--substituir]` | the `.rpw.toml` of the same file, with the notes in comments at its start |
| `rpw <comando>` | a command a plugin brings, such as `rpw hello Ana` |
| `rpw servir [--endereco HOST:PORTA] [--executores N]` | the server: HTTP with sign-in (`/health` open; `/api/ci/jobs`, `build`, `log?after=`, `queue` and the routes of the plugins behind a token), the executors and the triggers of the jobs; it stops on Ctrl+C or `SIGTERM` |
| `[echo SENHA \|] rpw usuario criar NOME [--papel P] [--senha-definitiva]` | someone who may sign in, as `Executores` (asks for builds) or `Leitores` (reads). With no password in the input, the server makes a provisional one and says it once. Either way they choose their own on the first entry, but with `--senha-definitiva`, for automation. On a server with nobody, the first is an administrator and the password is needed |
| `rpw usuario senha NOME` | a new provisional password, for who forgot theirs |
| `rpw usuario chave NOME [--nome TEXTO] [--dias N]` | a key of a program that acts as `NOME`, made on the machine of the server; it shows once |
| `rpw usuario chaves NOME` / `revogar-chave NOME CHAVE` | their keys, without the values, and one of them ended, by its name or the start of its id; the others go on |
| `rpw --self-test` | a core in memory with a fake plugin for every point, and builds through them |
| `rpw rodar JOB [--param NOME=VALOR]... [--esperar]` | asks a server for a build (`POST /api/ci/run`); `--esperar` follows its log and ends with 0 only when it passed |
| `rpw status JOB [NUMERO]` / `log JOB NUMERO [--seguir]` / `resumo` | the build (the last one with no number; the stage that runs shows as `running`, with its time so far), its log (followed to its end, ending with the result of the build) and every job with its last build and the queue |
| `rpw esperar JOB N [N…] [--ultimo] [--prazo 30m]` | waits for builds already asked without following the log; ends with the worst result, 8 when the time runs out ([exit codes](docs/ai.md#exit-codes)) |
| `rpw evidencia JOB NUMERO PASTA` | downloads the artifacts of the build and its `log.txt` to `PASTA` |
| `rpw aplicar ARQUIVO [--remover] [--servidor URL]` | the configuration as code: jobs, folders and plugins of a `rpw.toml`, applied to the folder of data or to the server running (`servir --config ARQUIVO` applies it when it starts) |
| `rpw servico instalar\|remover\|estado [--memoria 1G] [--endereco …]` | the server as a service of the system: systemd with `MemoryMax`, launchd, or a task of Windows |
| `rpw --versao` | the version |

`--format json` gives the lists and the details as JSON, for agents. The folder of data is
`--dados PASTA`, `RPW_HOME` or `~/.rpw`. External plugins are found in its `plugins/`
folder and in each `--plugins PASTA`.

### From the terminal, against a server

`rodar`, `status`, `log`, `resumo` and `evidencia` speak to a running server, not to the disk:
`--servidor URL` (or `RPW_SERVIDOR`, `http://127.0.0.1:8080` unless said) with a key in
`RPW_TOKEN`. A key for a program is made once, signed in:

```bash
TOKEN=$(curl -s -X POST http://127.0.0.1:8080/api/auth/token -H 'Content-Type: application/json' -d '{"name":"ana","password":"…"}' | jq -r .token)
curl -s -X POST http://127.0.0.1:8080/api/auth/keys -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' -d '{"name":"terminal"}'
```

```bash
export RPW_TOKEN=…
rpw rodar apps/site --param E2E=true --esperar
rpw evidencia apps/site 12 ./evidencia --format json
```

Every one takes `--format json`; `log --seguir --format json` gives one line of JSON per line of
the log. A server that does not answer is named, and a missing key says how to put it.

### As a service

`rpw servico instalar` writes the file of the system's manager of services and starts the
server with it, with the data of `--dados` and the binary the installer put in place (or this one):

| System | File | What it gives |
|---|---|---|
| Linux | `~/.config/systemd/user/rpw.service` (`/etc/systemd/system` with `--sistema`) | `Restart=on-failure`, `MemoryMax=` from `--memoria`, `SIGTERM` to stop; a service of a user runs with the machine after `loginctl enable-linger` |
| macOS | `~/Library/LaunchAgents/dev.ravenrs.rpw.plist` (`/Library/LaunchDaemons` with `--sistema`) | starts at login, starts again when it falls (launchd waits 10 s), output in `<dados>/logs`; macOS enforces no memory limit |
| Windows | a task of the Task Scheduler | starts at logon (at boot as SYSTEM with `--sistema`), again a minute after it falls; no memory limit |

`RCI_SERVICO=1 sh install.cmd` (or `set RCI_SERVICO=1` before the `.cmd` on Windows) installs or
restarts the service at the end of the installation, so an update runs the new binary.
`rpw servico estado` ends with 0 only while it runs. `--painel PASTA` and `--config ARQUIVO` go to the service too,
with their whole paths; a folder or a file that is not there is refused, with 2.

### The configuration as code

`rpw.toml`, kept in a repository, says what the server has:

```toml
url = "https://ci.empresa.dev"

[plugins.cron]
settings = { tick_ms = 1000 }

[folders]
apps = "Aplicativos"

[[jobs]]
name = "apps/site"
description = "Publica o site"      # what it is for; wins over the pipeline's [pipeline].description
file = "pipelines/site.rpw.toml"    # or pipeline = """…"""; format = "toml" unless said
keep_builds = 30
settings = { triggers = [{ id = "cron", every = "1h" }, { id = "api" }], scm = { id = "git", url = "…" } }
```

- `rpw aplicar rpw.toml --servidor URL` (an administrator's key in `RPW_TOKEN`)
  applies it to the server running, which watches the triggers of what changed at once: no
  restart. With no server named, it applies to the folder of data.
- A job that did not change is left as it is; one no more in the file stays, and is said, until
  `--remover`. Credentials and builds are never touched. A field the file does not know is
  refused, naming the job and the field.
- Every pipeline is read before anything changes, as `rpw validar` and a build read it (#1267). One
  with an error refuses the whole file, saying the file and the line, and every job stays as it was.
  What only a build can tell is left to it: a pipeline that comes from the repository or takes other
  files of it, and one whose format is of a plugin that is off, or that this same file configures.
- `POST /api/ci/jobs` saves one job (JSON, with its pipeline) and `POST /api/ci/config[?remover=1]`
  a whole configuration: only administrators. For a pipeline with an error both answer 400
  `pipeline`, with `errors` (`job`, `line`, `message`), and nothing changes.

## A job of many branches on GitHub

The model job holds the settings; the core keeps one job per head under it (`repo/main`,
`repo/PR-12`), each with the `.rpw.toml` of its own head, and asks for a build when a head
moves:

```json
{
  "branches": { "id": "github", "repository": "dono/repo", "credential": "github", "branches": ["main"] },
  "scm": { "id": "git", "url": "https://github.com/dono/repo.git", "credential": "github" },
  "status": [{ "id": "github", "repository": "dono/repo", "credential": "github", "context": "rpw" }],
  "triggers": [{ "id": "scan", "every": "5m" }]
}
```

- Pull requests of forks are left out (`"forks": true` takes them), and a pull request is built
  merged onto its target; its status goes to its own commit.
- The job of a head that is gone is removed (after `branches.orphan_days` days, 0 unless said).
- The token is a credential: `echo '{"token": "ghp_…"}' | rpw credencial criar github --tipo token`.

## A repository on Azure DevOps

The parameterized pipeline of an Azure DevOps repository is a job that fetches with the plugin
`azure-devops`, takes requests from the API and tells the pull request:

```json
{
  "scm": { "id": "azure-devops", "url": "https://dev.azure.com/org/projeto/_git/repo", "credential": "azure",
           "reference": { "pull_request": { "number": 7, "target": "main" } }, "merge_onto_target": true },
  "status": [{ "id": "azure-devops", "repository": "https://dev.azure.com/org/projeto/_git/repo", "credential": "azure" }],
  "triggers": [{ "id": "api" }]
}
```

- The PAT is a credential: `echo '{"token": "…"}' | rpw credencial criar azure --tipo token`
  (scope Code, read and status).
- Azure DevOps has no `refs/pull/N/head`: the plugin asks its API where the pull request comes
  from and fetches that branch, with the checkout of the plugin `git`.
- The status goes to the pull request built (`pullRequests/N/statuses`), else to the commit, with
  `context.genre` `rpw` (or `genre` in the entry): what a status policy of a branch asks for.
- Azure DevOps Server, or a test, takes the address of its collection in the configuration of the
  plugin: `{"api": "https://ado.empresa/colecao"}`.

## Build agents

The server can leave its builds to agents: `rpw-agent`, a program of about 16 MiB while it works that
connects out to the server (HTTP and SSE, nothing open where it runs), takes builds by a lease of
the queue and runs them with only the plugins each one needs. A job asks for one with
`agent = { label = "linux" }`; with no agent connected that has the label, a template brings one up
(`agent-local` on this machine, as another user; `agent-remote` on another, through SSH). An agent
that falls comes back and resumes its build; one that does not leaves it interrupted after the
grace time. Each agent may have limits of cores, memory (a cgroup of its own on Linux, and a watch
of its processes everywhere) and disk: `--nucleos 4 --memoria 8G --disco 50G`. See
[Build agents](docs/agents.md).

With more than one machine, a build goes to the one that is **idle**: the agents say the load and the
memory of their machines every 5 s, the least loaded one is offered each build, and a machine that is
busy with something else takes none. A build that waits says for what (`esperando máquina ociosa: mac
carga 4,6/CPU, fedora sem executor livre`). The machines may be a list, or those of a tailnet that
carry a tag ([A fleet through Tailscale](docs/agents.md#a-fleet-through-tailscale)), and `rpw machines`
shows them all.

```text
rpw agentes token linux-1 --rotulos linux
RPW_AGENT_TOKEN=rva_… rpw-agent --servidor http://ci.local:8080 --nome linux-1 --rotulos linux
```

## The plugins that come with it

| Plugin | Point | What it does |
|---|---|---|
| `format-toml` | pipeline format | reads `.rpw.toml`: stages, steps, parameters, `when`, `parallel`, `post`, `timeout`, `retry`, `lock`, `container`, `artifacts`, `junit`; every error with its line |
| `format-jenkinsfile` | pipeline format, command | reads a declarative `Jenkinsfile` straight, or converts it with `rpw converter Jenkinsfile [--saida .rpw.toml]`; what it cannot convert (Groovy code, steps with no counterpart; `withCredentials` becomes `credentials` on the steps) is listed with its line and refuses the job, and what Raven Pennyworth does alone (`checkout scm`, `cleanWs()`) is ignored, saying why. The flow is made by `format-toml` |
| `format-azure-pipelines` | pipeline format, steps, command, route | runs an `azure-pipelines.yml` as it is: templates, parameters, matrices, conditions and the usual tasks, each job a stage in the order of `dependsOn`. It publishes nothing unless an administrator says `azure.publicar` in the settings of the job: the `push` of an image, a `deployment` and a task of deploy are only told of in the log. `rpw azure conferir` checks a file and `rpw azure converter` writes its `.rpw.toml`. A part with no counterpart is an error on its line and nothing runs ([the guide](docs/migrating-from-azure-pipelines.md)). The flow is made by `format-toml` |
| `shell` | step | `sh`: runs a command in the folder of the build with each line in the log, `nice`, a time limit, cancelling, and the credentials it names as variables or secret files |
| `git` | scm, branch source | fetches a branch, a commit, or a pull request merged onto its target into the folder of the build; lists the branches of any git server and reads the pipeline of each from the branch itself (`branches = { id = "git" }`, `pipeline_from = "scm"`); the credential goes as a header, never as an argument |
| `lock` | step | named locks (`lock = "maquina"` in a stage) on the same files `flock` uses, let go when the build ends however it ends, never handed to the programs a step starts |
| `workspace-cleanup` | build hook | refuses a build when the disk of its folder has less free space than `workspace.min_free_gb` (5 GB unless said) |
| `api-trigger` | trigger, route | `POST /api/ci/run` with `{"job", "parameters"}` asks for a build of a job whose `triggers` say `{"id": "api"}`, for someone with the role `Executores` or an administrator |
| `cron` | trigger | `cron` (a schedule in a time zone, or `every = "1h"`) and `poll` (`git ls-remote` of a branch every `5m`, a build when it moved) |
| `webhook-github` | trigger, route | `POST /hooks/github`, public, for the webhook of a repository: a job with `{"id": "github-webhook", "repository": "dono/repo", "secret": "NOME"}` takes only what the secret of the credential `NOME` signed (`X-Hub-Signature-256`, checked before the body is read). With `branch`, a push to it asks for a build; without it, a push or a pull request (`opened`, `synchronize`, `reopened`, `closed`) asks for the scan of a job of many branches. A delivery sent again does nothing; a wrong signature is 401 with a line in the log |
| `credentials` | credential kinds | `token`, `user-password`, `ssh-key` and `arquivo`, sealed by name in the core's vault (the panel, `POST /api/ci/credentials`, or `rpw credencial criar NOME --tipo token [--servidor URL]`, the fields in JSON on the input); a plugin reads one with `Host::secret`, a `sh` with `credentials = { VAR = "nome" }`, and every log hides it |
| `github` | branch source, status | a job of many branches over a GitHub repository: the branches chosen and the open pull requests (forks left out), each with the pipeline of its own head, built merged onto its target, with the status sent to its commit |
| `docker` | steps, credential kind | `container` (a stage with `container = { image }`): the script in the image with the build's folder mounted and the agent's user, no file of root left; `docker-build`/`docker-push` with a `registry` credential; `compose` up with the wait for health; every container, network, volume and compose project of the build removed at its end, however it ends. Docker or Podman, through their command |
| `kubernetes` | step, credential kind | `kubectl` with `namespace` and `context` declared: `apply` and `rollout status`, the `kubeconfig` of the vault in a file of a moment; `ImagePullBackOff`, `OOMKilled`, `Pending` with no resource and a 403 told in clear words |
| `azure-devops` | scm, status | fetches a repository of Azure DevOps with the PAT of a credential, a pull request from its source branch merged onto its target, and sends the status to the pull request or the commit |
| `artifacts` | publisher, routes | keeps the files the patterns of `artifacts = [...]` find (`*`, `**`, `?`, nothing out of the folder), says which pattern found nothing, and gives them back: `GET /api/ci/artifacts?job=&number=` and `GET /api/ci/artifact?id=` |
| `junit` | publisher, route | reads the JUnit XML of `junit = [...]` with `ravenrs-junit`, keeps the count and the names of what failed with the build, and gives the trend of a job at `GET /api/ci/tests?job=` |
| `cargo` | step, publisher | `{ cargo = "clippy -p site -- -D warnings" }`: cargo with `--message-format=json-diagnostic-rendered-ansi` where it takes it, each diagnostic rendered in the log and kept with its file and line in the attachment `cargo-diagnostics.json` (kind `cargo`, the counts in its summary); one `CARGO_TARGET_DIR` per job kept between builds, held by a lock on a file; `ravenrs-xcache` as the `RUSTC_WRAPPER` with `xcache = true`. The format adds the publisher by itself |
| `email` | notifier | `{"notify": [{"id": "email", "to": ["ana@example.com"], "when": "falha"}]}` on a job: a message through `ravenrs-mail` with the job, the number, how it ended, how long it took, why, the commit and the panel; `when` is `falha` (the default), `mudanca` or `sempre`. The SMTP server and the credential `user-password` are in the plugin's settings |
| `webhook-out` | notifier | `{"id": "webhook", "url": "https://…", "secret": "NOME"}`: the end of a build posted as JSON, signed with `X-Rpw-Signature: sha256=…` when there is a secret, tried again after 1 s, 4 s and 16 s on a 5xx, a 429 or no answer, on a thread of its own |
| `explain` | routes | off from the start: why a build failed, in two or three sentences by a model of `ravenrs-ai` that runs out of the server's process (the socket of systemd of the subpackage `rpw-explicador`, or the program as a child), kept with the build; `rpw explicar JOB`, the tool `explicar` of the MCP |
| `fleet` | routes | the times a machine takes no build, every night or on some days (`schedule`), through `Host::hold_machine`; `GET /api/ci/fleet/schedule` says what comes next |
| `metrics` | routes, publisher | `metrics = true` keeps with the build what its steps measured (`::metrica nome=valor [unidade]` on their output, or lines in `$RPW_METRICAS`), and the summary shows it ([the pipeline](docs/pipeline.md#what-a-step-measures)). `GET /api/ci/metrics` for someone signed in, and `GET /hooks/metrics` with no sign-in when its settings say `open = true`: the queue, the builds kept by status, the last build of each job, the agents, the plugins, the memory of each external plugin and of the server, in the Prometheus format, from `Host::snapshot` |
| `agent-local` | agent launcher | brings `rpw-agent` up on the server's machine for a template of agents, as another user when it says one (`sudo -n`, or switched by root), so the server runs with `--executores 0` |
| `agent-remote` | agent launcher | brings `rpw-agent` up on another machine through `ssh` (the token on its input, a key of the vault when the template names one); the agent connects back. With `hosts`, a list or the machines of a tailnet with a tag, it picks the least loaded one that is idle |

```toml
[[parameters]]
name = "E2E"
type = "bool"

[[stages]]
name = "Teste"
steps = ["cargo test", { sh = "./e2e.sh", timeout = "5m" }]

[[stages]]
name = "Ponta a ponta"
when = { parameter = "E2E" }
steps = ["./e2e.sh"]

[post]
failure = ["echo falhou"]
```

The whole format is in the documentation of `crates/rpw-plugin-format-toml`.

## The panel

`crates/rpw-painel` is the panel, the same code on the desktop and in the browser, made only
of RavenRS components, as the design D-01 draws it (#919). It runs no code of the server: it reads
the API with `RemoteClient` and hears the topic `ci` of the live channel (`/api/live/ci`: `build`,
`line` and `plugins`), so a build's log and status arrive with no reload.

**Opening it as an app (#1176).** A click on Raven Pennyworth in the Launchpad, the Dock, the
menu Iniciar or the menu of applications runs `rpw` with no command and no terminal, and `rpw`
opens the panel of this computer's server: `rpw-painel` (beside `rpw`, in `~/.rpw/bin` or on the
`PATH`) with `--servidor` set to `RPW_SERVIDOR`, or else to the address of the service installed
here (`rpw servico instalar --endereco`, read back from its file), or else to
`http://127.0.0.1:8080`. The panel stays beside the clock (#1163). With no desktop panel
installed, the panel for the browser (`/painel/`) opens instead. From a terminal, `rpw` with no
command still says what it takes.

| Page | What it shows |
|---|---|
| Jobs | the queue, what runs and in which stage, the agents and the memory; the notice of a plugin switched off that a build waits for; every job with its last build, agent, duration and the trend of the last ten, Abrir and Disparar on each row |
| A build | the stages on a `FlowCanvas` with how each went and its time (a click shows only its log); the log in a `LogView` with a section per stage, `PASS`/`SLOW`/`FAIL` in their tones, "Seguir o fim" and "Baixar log"; tests, artifacts, parameters and the plugins of the build; the agent, the commit and Repetir/Cancelar |
| Histórico | every build of the server, the newest first |
| Fila e agentes | the last two hours on a `Scheduler`, a row per executor, agent and template (one that went away hatched); each build waiting with why, "Ligar o plugin" or "Subir na fila"; the agents with their labels and memory; "Adicionar agente" makes its token |
| Plugins | search and filter, each plugin's `Toggle` ("Recusado" with its reason when it did not load), its sheet with what it depends on, its permissions and its settings (Aplicar, Desligar) |
| Configuração | the pipeline of a job checked as you type, a new job, and Converter Jenkinsfile with the TOML beside it and each part not converted on its line |
| Credenciais, Usuários e papéis | the vault's names, people and their roles, the audit |

In a window narrower than 1100 pt the menu folds to icons and the details of a build go under its
log; on a phone the menu hides behind a button and a build's stages become a list. A plugin puts a
page in the menu or a tab on the page of a build through its model (`rpw_core::panel` says
how), leaves when switched off, and brings the scenarios that test its screens (see "Testing its
screens" in the guide of plugins).

```sh
cargo run --manifest-path tools/raven-pennyworth/Cargo.toml -p rpw-painel -- --servidor http://127.0.0.1:8080   # on the desktop
cargo xtask web raven-pennyworth                                        # for the browser
rpw servir --painel tools/raven-pennyworth/web                          # then open /painel/
```

Pictures of each page are in `docs/painel/`, drawn by
`RPW_TELAS=pasta cargo test --manifest-path tools/raven-pennyworth/Cargo.toml -p rpw-painel --test telas -- --ignored` over the server of the
tests: Jobs, a build (wide, narrow and on a phone), the queue, the plugins, the pipeline, a page of a
plugin, people, the history and Disparar.

## Writing a plugin

[docs/writing-a-plugin.md](docs/writing-a-plugin.md) explains both kinds, the manifest of an
external plugin, its protocol and how to test it. The example is [plugins/hello](plugins/hello),
in Python with only its standard library.

A plugin in Rust with the standard traits can also be compiled and installed by the system, with
no new `rpw`: `rpw plugins compilar PASTA`. The section "Um plugin Rust compilado pelo
sistema" of that page explains it, and [plugins/exemplo-rust](plugins/exemplo-rust) is the example.

## What comes for free

- **Nothing to write to keep things clean**: the folder of each build is removed at its end,
  however it ends, and so is every container, network, volume and compose project a step of Docker
  started, and every pod of an agent in Kubernetes.
- **Secrets hidden everywhere**: a value a plugin reads from the vault is replaced by `****` in
  every log, the server's and the build's, from the moment it is read.
- **A pipeline checked before it runs**: every error of `.rpw.toml` at once, each with its
  line, in the panel's editor as you type and when the job is saved.
- **Requests that join**: asking for a build equal to one still waiting gives the number of that
  one, so a burst of pushes does not queue ten equal builds.
- **A pull request built as it will be**: merged onto its target, with the status on its own
  commit.
- **A server that stops cleanly**: `SIGTERM` (systemd, `docker stop`, Ctrl+C) starts no build
  more and waits for the ones running up to `--prazo-parada` (15 s unless said); past it, it
  interrupts them, stopping their steps with everything they started, and only then goes. A
  server that was killed with no chance to do it leaves a note of each step's process group, and
  the next one stops what was left before it resumes the build (#1172).
- **Updates that wait for the builds**: `rpw drenar` (or the `%pre` of the RPM) stops handing out
  builds and waits for the ones running to end, so an upgrade never kills one in the middle
  (#1153).
- **The terminal and the agents of AI**: every command takes `--format json`, and `rpw rodar
  --esperar` ends with the result of the build as its code.

## Per platform

| | Linux | macOS | Windows |
|---|---|---|---|
| Server | yes; as a service of systemd with `MemoryMax`, or the RPM on Fedora | yes; as a service of launchd, with no memory limit | yes; as a task of the Task Scheduler, with no memory limit |
| `sh` steps | `sh -e -c` | `sh -e -c` | `cmd /C` |
| `nice` | yes | yes | said in the log and left |
| Priority while builds run ([`yield`](docs/pipeline.md#yield-who-gives-the-cpu-to-an-urgent-build)) | the urgent build goes in beside the long one, whose cgroup runs with a tenth of the weight of CPU and disk (`renice` where the service has no cgroup of its own) | the same, with the long one in the background band of the system | the urgent build goes in beside the long one, at the same priority (Job Objects, #1297) |
| Limits of an agent | cores, memory (a cgroup v2 of its own) and disk | cores and disk; memory by watching its processes | cores and disk; memory by watching its processes |
| An agent as another user | `sudo -n` or as root | `sudo -n` or as root | no |
| An agent on another machine (`agent-remote`) | yes | yes | being done in #906: the command line of `cmd` |
| Capacity (`--capacidade`, `--pressao-maxima`) | cores, memory, load, the wait for memory (PSI) and the limits of the control groups | cores, memory and load | cores and memory |
| Docker and Kubernetes steps | through `docker`/`podman` and `kubectl`, where they are installed | the same | the same |

The panel for the browser needs WebGPU or WebGL2; the panel on the desktop runs where RavenRS
does.

## When something goes wrong

The common ones, with what to do, are in [Running the server](docs/operations.md#when-something-goes-wrong):
a plugin missing (`falta o plugin X`), a build waiting for ever for an agent with its label, a
webhook answered with 401, a notice that never arrives, the vault that does not open. Where to look
first:

- `rpw plugins listar`: each plugin on, off or refused, with why;
- the log of the build: every line of the core starts with what it did (`aviso email: …`,
  `buscar o código: …`);
- the log of the server: `journalctl -u rpw` with the RPM, `docker logs` in a container;
- `rpw --self-test`: the core and every point of plugins, in memory, in a second.

## Feito com RavenRS: the memory it takes

Measured with `tools/raven-pennyworth/scripts/medir-memoria.sh` on 22/11/2026: binaries built in release,
the resident memory (RSS) as `ps` says it, on a Mac with Apple silicon (arm64, macOS 27.2). The
same script runs on Linux; those numbers come with the week beside Jenkins (V-03 of #803).

| | Server (`rpw servir`) | Agent (`rpw-agent`) |
|---|---|---|
| Idle, no agent connected | 13.8 MiB | — |
| Idle, one agent connected | 34.4 MiB | 15.6 MiB |
| Highest while a build runs on the agent | 35.9 MiB | 16.3 MiB |
| Size of the program | 13.6 MiB | 7.7 MiB |

The Jenkins it replaces, at home with two jobs, held 596 MB in its controller and 250 MB in its
agent, idle.

On Linux, on 23/11/2026, binaries built in release on a Fedora 45 (x86_64), the resident memory as
`/proc/<pid>/status` says it:

| | Server | Agent |
|---|---|---|
| Idle, no agent connected | 17.8 MiB (10 MiB of it the program's own pages) | — |
| Idle, one agent connected | 19.1 MiB | 12.5 MiB |
| Three agents connected | 19.5 MiB | — |
| Eight agents connected | 19.6 MiB | — |

Both are under their goals, 60 MB and 15 MB. Until #916 the server grew by 20 MiB with the second
agent that came in and 20 MiB more with the third, and kept it: each agent got a user whose random
password went through Argon2, which asks about 19 MiB for a hash, and the allocator kept that much
in each thread of HTTP that let an agent in (found with `heaptrack`). The user of an agent has no
password now, since it signs in with its key only, and the server holds the same with eight agents
as with one.

## Install it

### On Fedora, with the RPM

Each version of Raven Pennyworth has its RPM in the releases of the repository, under the tag
`rpw-v<versão>`:

```bash
sudo dnf install https://github.com/alexkads/RavenRS/releases/download/rpw-v0.1.3/rpw-0.1.3-1.fc45.x86_64.rpm
sudo rpw --dados /var/lib/rpw servico estado --sistema   # the address and the code of the first access
```

The package brings `rpw`, `rpw-agent` and the panel for the browser, and starts the
service `rpw` as the user `rpw`: data in `/var/lib/rpw`, the server on
`127.0.0.1:8090`, the panel at `/painel/`, `MemoryMax=256M`. Another address or limit goes in a
drop-in (`sudo systemctl edit rpw`). Removing the package (`sudo dnf remove rpw`) stops the
service and keeps the data. The RPM is made by `tools/raven-pennyworth/pacote/gerar-rpm.sh`, on a Fedora.

### With the installer

```bash
curl -fsSL https://raw.githubusercontent.com/alexkads/RavenRS/master/tools/raven-pennyworth/install.cmd -o /tmp/install.cmd && sh /tmp/install.cmd
```

### Updating

`rpw atualizar`, as an administrator, brings the server to the newest version through its own queue: it compiles as a
build, waits for the others to end and restarts ([how](docs/operations.md#updating)). With the RPM, it is the `dnf`.

## Tests

- `tools/raven-pennyworth/tests/suite`: the binary as a person and an agent run it.
- `crates/rpw-core/tests/suite`: the register, external plugins with real Python, the model,
  the queue and the life of a build (`lifecycle.rs`), the API (`api.rs`).
- `crates/rpw-plugin-format-toml/tests`: what the format reads, its errors, and pipelines run
  for real with `sh`.
- `crates/rpw-plugin-format-jenkinsfile/tests`: Jenkinsfiles converted and read by
  `format-toml`, each part not converted on its line, the command, and a converted pipeline run
  for real with the same log as the TOML written by hand.
- `crates/rpw-plugin-format-azure-pipelines/tests`: made-up pipelines of Azure converted and read
  by `format-toml`, each part not converted on its line, the command, the route, and builds run for
  real: order, variables a step sets, conditions after a failure, artifacts between jobs, and what is
  skipped for publishing.
- `crates/rpw-plugin-webhook-github/tests`: signed and unsigned deliveries, a secret of one
  repository naming another, a delivery sent twice, pull requests that move and ones that do not;
  `tests/suite/webhook.rs` does it on `rpw servir` with a credential of the vault.
- `crates/rpw-plugin-cargo/tests`: a crate the test makes, compiled for real: an error and a warning in the log and in the attachment, the target of a job kept between builds and apart from another job's, a missing cargo and a missing `ravenrs-xcache`.
- `crates/rpw-plugin-email/tests` and `crates/rpw-plugin-webhook-out/tests`: builds run in the core telling a mailer of the test and an HTTP server of the test on a free port; `falha`, `mudanca` and `sempre`, the signature, the tries again and what a job says wrong.
- `crates/rpw-plugin-metrics/tests` and `tests/suite/metrics.rs`: the series of a picture of the server, of a core with builds, and the two routes on `rpw servir`.
- `crates/rpw-plugin-shell/tests`: the step `sh`, with scripts for `sh` and for `cmd`.
- `crates/rpw-plugin-git/tests`: a real repository made by the test, cloned by `file://`.
- `crates/rpw-plugin-lock/tests`: two executors, a holder outside, a program left running.
- `crates/rpw-plugin-workspace/tests`: a build refused for room on the disk.
- `crates/rpw-plugin-github/tests`: a GitHub of the test's own on a free port and a real repository: the scan, the builds merged, the statuses.
- `crates/rpw-plugin-docker/tests`: the machine's real Docker or Podman (`rust:1`, an image that does not exist, a cancelled build, compose with health); skipped, saying so, with no engine or with an engine of another machine.
- `crates/rpw-plugin-kubernetes/tests`: `kubectl-falso`, a kubectl in Rust that answers what each test says, for the arguments, the kubeconfig and each message of a stuck rollout.
- `crates/rpw-plugin-azure-devops/tests`: an Azure DevOps of the test's own and a real repository: the pull request from its source branch, merged, the statuses with the PAT, a PAT refused.
- `crates/rpw-plugin-artifacts/tests`: the patterns, a link out of the folder, a build that keeps its files and the routes.
- `crates/rpw-plugin-junit/tests`: two builds with reports copied by `sh` or `cmd`, one broken, and the trend.
- `tests/suite/remote.rs`: the commands of the terminal against `rpw servir` on a free port.
- `tests/suite/config.rs`: a file applied to a server running, its `cron` job built by the schedule, the file changed and applied again with no restart, `--remover`, and the routes refused to who is not an administrator.
- The service is tested by its files on every system and was run for real on macOS (launchd): it
  came up, answered `/health`, came back after a `kill -9` and left nothing.
- `crates/rpw-plugin-api/tests/suite`: each point through its fake plugin.

The tests of external plugins say they skip when there is no Python 3.
