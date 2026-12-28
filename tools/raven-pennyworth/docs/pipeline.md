# The pipeline: `.rpw.toml`

A pipeline says what a build does: its stages, the steps of each stage, the parameters a person
or a program gives it, the conditions of each stage, what runs at the end, and what the build
keeps. It lives in a file `.rpw.toml` in the repository, so it changes with the code it
builds; a job of many branches reads the file of each branch from that branch.

The format is read by the plugin `format-toml`. It is TOML with no programming: a pipeline is a
description, so the server can show its stages before running it, refuse what is wrong before
anything starts, and run it the same way on every machine. What needs a program goes in a
script that a step runs. Two other files are turned into this format first: a declarative
`Jenkinsfile`, by `format-jenkinsfile` ([Moving from Jenkins](migrating-from-jenkins.md)), and an
`azure-pipelines.yml`, by `format-azure-pipelines`
([Running and moving from Azure Pipelines](migrating-from-azure-pipelines.md)).

## A whole pipeline

```toml
# Keys at the top come before the first table, or TOML puts them inside it.
artifacts = ["target/release/site", "target/*.tar.gz"]
junit = ["**/junit.xml"]

[pipeline]
description = "Compila e publica o site"
timeout = "30m"
keep = 10
agent = { label = "linux" }

[environment]
CARGO_TERM_COLOR = "always"

[[parameters]]
name = "E2E"
type = "bool"
default = false
description = "Roda os testes de ponta a ponta"

[[parameters]]
name = "ALVO"
type = "choice"
choices = ["web", "desktop"]

[[stages]]
name = "Build"
steps = [
  "cargo build --release",
  { cargo = "clippy -- -D warnings", name = "Clippy" },
]

[[stages]]
name = "Testes"
parallel = [
  { name = "unidade", steps = ["cargo test"] },
  { name = "web", steps = ["npm test"] },
]

[[stages]]
name = "Ponta a ponta"
when = { parameter = "E2E" }
timeout = "20m"
retry = 1
lock = "navegador"
container = { image = "mcr.microsoft.com/playwright:v1.50.0", env = { CI = "1" } }
steps = ["./e2e.sh ${ALVO}"]

[[stages]]
name = "Publica"
when = { branch = ["main", "release/*"] }
steps = [{ uses = "docker/docker-push", with = { image = "ghcr.io/dono/site:${BUILD_NUMBER}", credential = "ghcr" } }]

[post]
always = ["./limpa.sh"]
failure = ["./avisa.sh"]
```

## How a build runs it

1. **Before any step**, the core makes the build's folder, fetches the code (the `scm` of the job)
   and asks each hook (`workspace-cleanup` refuses a build with no room on the disk).
2. **The stages run in order**, each step in order. A step that fails stops the build, unless it
   is tried again (`retry`). A stage whose `when` does not hold has its steps switched off: they
   are shown as skipped and the build goes on.
3. **`parallel`** branches leave from the step before, run at the same time (#1162) and meet after the stage,
   each with a log of its own. When one fails, the others are cancelled, unless the stage says `fail_fast = false`.
   An agent older than 0.1.27 runs them one after the other.
4. **At the end**, however it ended: the `post` steps that apply, the publishers (`artifacts`,
   `junit`, the diagnostics of `cargo`), the status of the commit, the notices, and the folder is
   removed.

## `[pipeline]`

| Field | Value | What it does |
|---|---|---|
| `description` | a text | what the job is for, in one sentence. The panel shows it under the job's name, and `rpw resumo` and the MCP give it; a build asked with no objective takes it as its own (#1214). The `description` of the job in the server's `rpw.toml` (`[[jobs]]`) wins over it. With neither, they show "sem objetivo escrito", and `rpw validar` warns, without refusing the file |
| `timeout` | a period: `30s`, `10m`, `1h30m`, `500ms` | the whole build; when it passes, the build is cancelled, saying why |
| `keep` | a number | how many builds of the job are kept; the older ones go, with their logs and attachments |
| `keep_daemons` | `true` or `false` | what the steps detached (a daemon of Gradle) is stopped at the end of the build and named in the log; with `true` it stays, and the log only lists it (#964, [What a build leaves behind](agents.md#how-a-build-finds-what-detached)) |
| `yield` | `"yes"` (unless said), `"no"` or `"exclusive"` | whether a build of it gives the CPU to a build of higher priority that comes to the same machine while it runs, for the stages and steps that do not say ([`yield`](#yield-who-gives-the-cpu-to-an-urgent-build)) |
| `agent` | `"any"`, `{ label = "linux" }`, `{ requires = ["os:linux"] }`, `{ docker = { … } }`, `{ kubernetes = { … } }` | where the build runs. `any` (the default) is any executor of the server or agent. A label waits for an agent with it, and a template of agents brings one up when none is connected ([Build agents](agents.md)). `docker` and `kubernetes` bring an agent up in a container or a pod for this build. The rest is in [`agent`](#agent-what-the-machine-has-to-have) |

### `weight` and `resources`: how much of the machine it takes

```toml
[pipeline]
resources = [
  { when = { parameter = "COMPLETO" }, cpu = 8, memory = "6G" },
  { cpu = 2, memory = "1G" },
]
```

| Field | Value | What it does |
|---|---|---|
| `weight` | a number of cores | the short way: `weight = 4` is `resources = { cpu = 4 }` |
| `resources` | `{ cpu, memory }`, or a list of them with `when` | the cores and the memory the build takes. Of a list, the first whose `when` holds counts: `{ parameter = "X" }` holds when the parameter is true, and a text is a condition over the parameters, `"params.MODO == 'lint'"` |

A build that says nothing takes one core and no memory. On a server or an agent with `--capacidade`, the builds that
fit run together and the others wait, saying why ([capacity](operations.md#how-much-runs-at-once)).

The steps of a build that says its weight get its share in `RPW_NUCLEOS`, `CARGO_BUILD_JOBS` and
`NEXTEST_TEST_THREADS`, so that two builds together divide the machine in place of each taking it whole. The branches
of a `parallel` divide the share of the build among them; a branch has no weight of its own. What `[environment]` or
the `env` of the stage sets wins.

### `yield`: who gives the CPU to an urgent build

The priority of a build (`rpw rodar --prioridade N`, `priority` in a `cron` trigger, `prioridade` in the MCP) orders the
queue, and it also holds while builds run (#1438). A short build of higher priority does not wait for a long one of
lower priority: it runs beside it, and the long one runs with a smaller share of the CPU meanwhile. Nobody is stopped
or paused, and the share comes back when the short one ends.

```toml
[pipeline]
description = "A bateria da noite: testa o dev de cada repositório"
yield = "yes"                  # what a pipeline that says nothing is
weight = 6

[[stages]]
name = "Loja"
steps = ["make lint", "make test"]

[[stages]]
name = "Desempenho"
yield = "exclusive"            # it measures time: nothing runs beside this stage
steps = ["make bench", { sh = "./relatorio.sh", yield = "yes" }]
```

| Value | What the build does when one of higher priority comes |
|---|---|
| `"yes"` (unless said) | it gives the CPU: the urgent build goes in even with no core left of the capacity, and over the rule of the idle machine (`--max-load`); the share of this one goes down while the other runs and comes back after |
| `"no"` | its share is never lowered. The urgent build runs beside it only when it fits in what is left; otherwise it waits, and says `não cabe: pede 2 núcleos, sobra 1, e loja #7 não cede a CPU` |
| `"exclusive"` | it does not share the machine. While it runs nothing else starts there, whatever its priority (`espera medida #3, que não divide a máquina`), and it starts only with the machine empty (`não divide a máquina: espera loja #7 terminar`). In `[pipeline]` that is the whole build; in a stage or a step, the stage. For what measures time: performance, frame rate, audio latency, a timed test on an emulator |

- It is said in `[pipeline]`, in a stage and in a step; the step wins over its stage, and the stage over the pipeline.
- **`"no"` in one step is for the whole build**: it never gives.
- **`"exclusive"` in a stage, or in one of its steps, is for that stage while it runs.** The rest of the build shares the
  machine. Before the stage, and before its `lock`, a step waits until no other build runs there
  (`esperando a máquina só para este estágio, com loja #7`), and after it another shares the machine again. While the
  stage waits, only a build of higher priority comes; while it runs, none does. Two builds that wait for the same have
  the machine one after the other. The wait counts in the `timeout` of `[pipeline]`, and not in the one of the steps. It is
  let go when the build ends, however it ends; an agent that starts again in the middle of the stage goes on without it.
- **Memory is never given.** An urgent build that does not fit in the memory of the capacity waits, as every other.
  And it goes in over the cores or the load only with memory really free on the machine: measured there, with no swap
  counted, what the build says it takes and a tenth of all the memory besides. While one build gives the CPU, a third
  comes by the same measure. One that waits for it says `pouca memória livre para rodar ao lado de quem cede a CPU: há
  1,0 GB, e são precisos 1,0 GB dele e 1,6 GB de folga`.
- **The build that gives is never left without CPU.** Its share goes down to a tenth of the usual weight, not to none,
  and for 30 minutes in a row at most: past them it has its whole share back with the urgent build still beside it, and
  keeps it for 30 minutes more before it gives again.
- **A build alone runs as it always did**: nothing touches its processes while no build of higher priority is beside it.
- **Two builds of the same priority** change nothing for each other: what fits runs together, as it always did.
- **How the share goes down** depends on the system: the weight of the cgroup of the build on Linux (`cpu.weight` and
  `io.weight`, a tenth of the usual), the background band on macOS, and nothing yet on Windows, where the two run side
  by side at the same priority ([Priority while builds run](agents.md#priority-while-builds-run)).
- **What is kept.** The log of the build that gave says when (`cedendo a CPU a site/publicar #2186, de prioridade
  maior (cpu.weight 100 → 10)`, `CPU de volta: cedeu por 42 s a site/publicar #2186`), and its summary says the whole:
  `cedeu a CPU por 42 s a site/publicar #2186`, in `rpw status` (the line `prioridade:`), `rpw resumo`, `resumo.md`,
  the API (`yielded` in `/api/ci/build`, `yielded` and `yielded_words` in the summary) and the MCP. A build that never
  gave has no such line.
- An agent of a version before this one lowers nobody, so the server gives it nothing over what it has left.

### `agent`: what the machine has to have

```toml
[pipeline]
agent = { requires = ["os:linux", "tool:cargo"], prefers = ["host:oficina"] }
```

| Field | Value | What it does |
|---|---|---|
| `label` | a label | only an agent with it; the same as one more item of `requires` |
| `requires` | a list of tags | the machine has to have them all |
| `prefers` | a list of tags | a machine with one of them looks better when the end it promises is close |
| `pin` | `true` or `false` (unless said) | the build stays on the first machine it was given |
| `redistribute` | `true` (unless said) or `false` | `false` leaves the job out of the redistribution |

A tag is a label somebody gave the agent, or what the machine says of itself: `os:linux`,
`os:macos`, `os:windows`, `arch:arm64`, `arch:x86_64`, `tool:cargo` (also `rustc`, `node`, `pnpm`,
`docker`, `podman`, `xcodebuild`, `xcrun`, `git`, `java`, `flutter`), `plugin:docker`, `host:NAME`.

**A job that says nothing is read from its steps**: a step `cargo` needs `tool:cargo`, a script that
calls `xcodebuild` or `xcrun` needs `os:macos`, one that calls `docker` needs `tool:docker`, and a step
of a plugin needs that plugin. What was read this way is said as "deduzido". `requires`, even `requires = []`,
switches the reading off.

## `[placement]`

How to choose among the machines that can run the build. Nothing here is needed: what each field does
when it is not there is in the table, and [Where a build goes](agents.md#redistributing-the-queue)
says how the end on each machine is worked out.

```toml
[placement]
strategy = "local-first"
max_wait = "5m"
```

| Field | Value | What it does |
|---|---|---|
| `strategy` | `fastest` (unless said), `local-first`, `spread`, `stay` | the machine where it ends sooner; the machine it was asked on, until `max_wait`; the least loaded of those that end about the same; never another machine |
| `min_gain` | `"20%"` | how much sooner it has to end to leave the machine it is on |
| `min_gain_secs` | `60` | and how many seconds sooner, both |
| `max_moves` | `2` | how many times a build that waits changes machine |
| `max_wait` | a period | after it, the build goes to the machine that starts it first, even when it ends later there. `local-first` waits 5 minutes unless said |
| `avoid` | a list of tags | machines to take only when there is no other |
| `weights` | `{ memory = 1, cpu = 1, warm = 1 }` | how much each part of the forecast counts, from 0 to 10: the memory missing, the CPU in use, the cache still warm |
| `decide` | a command | [the job chooses](#decide) |

### `decide`

A command that gets in its input one JSON with the machines that can run the build, `{job, number,
machine, candidates: [{machine, end_ms, …}]}`, and writes one of three answers:

```text
{"machine": "oficina"}      this one
{"stay": true}              where it is
{"veto": ["notebook"]}      any but these
```

It runs on the server's machine, in the checkout of the build when there is one, with no network, for
2 s at most, and not more than once a minute for each build. An answer that is late, broken, or names a
machine that is not a candidate is said in the notes of the build, and the usual decision stands.

## `[environment]`

Variables of every step, as text. They join the ones the core gives each build:

| Variable | Value |
|---|---|
| `JOB_NAME` | the job, by its path: `apps/site/main` |
| `BUILD_NUMBER` | the number of the build in the job |
| `BRANCH_NAME` | the last part of the job's name: `main`, `PR-12` |
| `WORKSPACE` | the build's folder |
| `GIT_COMMIT` | the commit built, when code was fetched |
| each parameter | its value, under its own name: `E2E`, `ALVO` |

A secret never goes here: it goes in the vault (`rpw credencial criar`), and the plugin that
needs it reads it by name. Every log hides each secret read.

## `[[parameters]]`

| Field | Value |
|---|---|
| `name` | the name, which is also the variable the steps read |
| `type` | `bool`, `text` (the default), `choice` (one of a list), `choices` (several of a list) or `checkout` (the folder of a repository) |
| `default` | the value when none is given; for `choices`, a list: `["pedidos"]` |
| `choices` | for `choice` and `choices`, the values a person picks from |
| `description` | what the panel says beside it |

A build asked through the API, the panel or `rpw rodar JOB --param NOME=VALOR` gets the
values; a value of the wrong kind is refused before the build starts. A parameter the request
does not say gets its `default`, as in Jenkins, and the build keeps it. A value that comes as
text (the command line, a form) is read as its parameter's kind: `true`, `false`, `1`, `0`, `sim`
and `não` for a `bool`, a number for a number, and values split by commas for `choices`
(`--param SUITES=pedidos,pagamentos`).

`choices` is several of a list (#932): the panel's Disparar shows the values as tags to pick, the
build keeps the list, and a step reads it as one variable with the values joined by commas,
`SUITES=pedidos,pagamentos`. A value not in `choices` is refused before the build.

`checkout` is the folder of a git checkout on the machine of whoever asks (#1216). A step reads it as
any text, and the build can still go to another machine: when the folder has nothing to commit and its
commit is on the remote, that machine brings the same commit and the parameter holds its folder there.
A `text` with a path keeps the build on the machine where the path is, and the build says so.

A parameter can also name what the job fetches: `scm = { …, reference = { branch = "${BRANCH}" } }`
in the job's settings fetches the branch the person asked for.

## `[[stages]]`

| Field | Value | What it does |
|---|---|---|
| `name` | text, one per stage | what the panel and the log show |
| `steps` | a list of steps | what the stage does, in order |
| `parallel` | a list of `{ name, steps }` | branches instead of `steps` (one or the other), which run at the same time |
| `fail_fast` | `true` (unless said) or `false` | with `parallel`: whether a branch that fails cancels the others |
| `needs` | a stage's name, or a list | the stages that have to end before this one. Not said, the stage above it; `[]`, none, so it starts at once ([The order of the stages](#the-order-of-the-stages)) |
| `when` | `{ branch = …, pull_request = …, parameter = …, result = …, only_needs = … }`, or a text, `"os == 'linux'"` | when it runs; every condition given must hold |
| `env` | `{ NOME = "valor", … }` | variables of every step of the stage; they win over `[environment]` |
| `timeout` | a period | the limit of **each** step of the stage |
| `retry` | a number | how many more times each step is tried when it fails |
| `lock` | a name, or `{ name, path }` | one build at a time holds it, across jobs and with scripts outside Raven Pennyworth (plugin `lock`); with `path`, the lock is that file, so a build waits for the lock a machine's scripts already `flock` (`lock = { name = "oficina", path = "~/oficina/.trava-compilacao" }`; `~/` is the home of whoever runs the step, the agent's user on an agent) |
| `nice` | a number | each `sh` runs under `nice -n N` (Linux and macOS) |
| `yield` | `"yes"`, `"no"` or `"exclusive"` | whether the steps of the stage give the CPU to a build of higher priority; it wins over the one of `[pipeline]` ([`yield`](#yield-who-gives-the-cpu-to-an-urgent-build)) |
| `container` | `{ image, args, env }` | each `sh` of the stage runs in the image, with the build's folder mounted (plugin `docker`) |
| `credentials` | `{ VARIAVEL = "nome", … }` | each `sh` of the stage gets credentials of the vault as variables ([Credentials in a step](#credentials-in-a-step)) |
| `unstable` | a list of exit codes, `[3]`, or `true` for any | each `sh` of the stage that ends with one of them leaves the build unstable and the next steps run ([Unstable](#unstable)) |

### `when`

| Condition | Holds when |
|---|---|
| `branch = "main"` or `["main", "release/*"]` | the head of the job is one of them; a pattern ending in `*` takes what starts with it |
| `pull_request = true` | the job is of a pull request (`PR-12`); `false` holds for a branch |
| `parameter = "E2E"` | the parameter is true, decided as the build runs |
| `result = "failure"` | something before it failed. `"success"` (what a stage with no `result` does) holds when nothing did, and `"always"` either way |
| `only_needs = true` | one of the stages of `needs` ran, and `result` looks only at them ([The order of the stages](#the-order-of-the-stages)) |

`branch` and `pull_request` are decided when the pipeline is read, by the name of the job.
`parameter`, `result` and `only_needs` are decided as the build runs, so a stage skipped by them is
shown as skipped.

A step takes a `when` too, with `branch`, `pull_request` and `result`:

```toml
[[stages]]
name = "Testes"
steps = [
  "./sobe.sh",
  "./testa.sh",
  { sh = "./junta-relatorios.sh", when = { result = "always" } },
  { sh = "./guarda-telas.sh", when = { result = "failure" } },
]
```

There, `result` looks at the steps before it **in the stage**. A stage's looks at the stages it
needs and at everything those needed.

### The order of the stages

A file that says none of `needs`, `when.result` and `when.only_needs` runs its stages one after the
other and stops at the first step that fails. Saying any of them, on any stage or step, changes what
a failure does: **what does not depend on it goes on**.

```toml
[[stages]]
name = "Build"
steps = ["./compila.sh"]

[[stages]]
name = "Testes"
needs = ["Build"]
steps = ["./testa.sh"]

[[stages]]
name = "Documentação"
needs = ["Build"]
steps = ["./documenta.sh"]

[[stages]]
name = "Pacote"
needs = ["Testes", "Documentação"]
steps = ["./empacota.sh"]

[[stages]]
name = "Aviso"
needs = ["Pacote"]
when = { result = "failure" }
steps = ["./avisa.sh"]
```

- Stages run in an order where each comes after the ones it needs; among the free ones, the order
  of the file. One stage runs at a time; what runs at the same time are the branches of a `parallel`.
- When `Testes` fails, `Documentação` still runs, `Pacote` does not (the log says why) and `Aviso`
  does. The build ends **failed**: nothing that runs after undoes it.
- A stage that a `when` left out is not a failure, and the ones that need it run.
- A stage that has no stage before it (the first, or one with `needs = []`) has no result to look
  at, and a `when.result` or `when.only_needs` there is refused, as is one in `post`, which has `success` and `failure`.
- `when = { only_needs = true }` looks only at what the stages of `needs` did **themselves**: what
  failed before them does not count, and the stage runs only when at least one of them ran. With
  `result = "always"` it is the stage that cleans up after another, and stays quiet when that one
  never started. The build does not forget the failure: the stages after it still see it.
- A name that is no stage, and a circle (`Build → Testes → Build`), are errors with their line.
- A build that is cancelled, or passes its `timeout`, stops: not even `always` runs. For what has
  to run then, use `post`.

**A `when` of text** is a condition on the machine the build is on, decided there (#1216). It goes in a
stage or in one step, which the others do not wait for:

```toml
[[stages]]
name = "Testes"
steps = [
  "cargo nextest run",
  { sh = "./so-no-linux.sh", when = "os == 'linux'" },
  { sh = "xcodebuild test", when = "os == 'macos' && params.E2E" },
]
```

It knows `os` (`linux`, `macos`, `windows`), `arch` (`arm64`, `x86_64`), `machine`, `cpus` and
`params.NAME`; it compares with `==`, `!=`, `<`, `<=`, `>` and `>=`, joins with `&&` and `||`, and takes
texts between single quotes. A name it does not know is an error of the file. A step under a condition
on the machine asks nothing of it: the `xcodebuild` above does not keep the build off Linux.

## Steps

| Form | What it is | Plugin |
|---|---|---|
| `"cargo test"` | a command, run by `sh -e -c` (by `cmd /C` on Windows) | `shell` |
| `{ sh = "./e2e.sh", name = "Ponta a ponta", timeout = "5m", retry = 2, nice = 10 }` | the same, with a name, a limit, tries again and a priority | `shell` |
| `{ sh = "./publica.sh", credentials = { NPM_TOKEN = "npm" } }` | the same, with credentials of the vault as variables, added to the stage's | `shell` |
| `{ sh = "./servico.sh &", keep_daemons = true }` | what the command leaves running stays after the step and after the build; without it, what stayed in the group of the command is stopped when the command ends, what detached is stopped at the end of the build, and the log names them | `shell` |
| `{ sh = "./monkey.sh", waits_device = true }` | the step waits for a phone or an emulator, whose work is not of its processes: with the host at no CPU and no line for minutes it says `esperando o aparelho há 15 min` and never `parado` (#1438). A step that says nothing counts as one while it runs `adb` or `simctl`; `false` switches that off | `shell` |
| `{ sh = "xcodebuild …", activity_dir = "build/rpw-dd" }` | the folder whose files the step's activity counts (the workspace when not given): while a step runs, every 5 s the panel, `rpw status`, `rpw resumo` and the MCP show its processes (with the descendants that left its group, as the `SWBBuildService` of `xcodebuild` and its compilers), CPU, memory, the time since its last line, the files written in the last minute and the file it holds open for writing ("escrevendo em build/rpw-xcodebuild.log", for a step that sends its output to a file). "parado há X min, sem CPU" comes only with proof: 5 min without a line nor CPU, no file written in the folder in the last minute and none open for writing written lately; without that proof the flow says only "sem saída há X min"; a folder out of the workspace and of the temporary folder is not read, and the activity says why. The CPU and memory of each sample stay with the build, as a series per step, with the peak and the average (#1208) | `shell` |
| `{ sh = "./mede.sh", yield = "exclusive" }` | any step: whether it gives the CPU to a build of higher priority; it wins over its stage's, and one `exclusive` step makes the whole build not share the machine ([`yield`](#yield-who-gives-the-cpu-to-an-urgent-build)) | |
| `{ sh = "./faxina.sh", unstable = [3] }` | ending with 3 leaves the build **unstable** (yellow) and the next steps run; another code that is not 0 fails it | `shell` |
| `{ sh = "./so-no-linux.sh", when = "os == 'linux'" }` | any step, run only when the [condition](#when) holds | |
| `{ sh = "npm ci", dir = "site" }` | the command runs in that folder of the build's; one that leaves it, or is not there, fails the step | `shell` |
| `{ sh = "./testa.sh", env = { CI = "1" } }` | variables of this step alone; they win over the stage's and the build's | `shell` (and any other step) |
| `{ sh = "…", shell = "bash" }` | who reads the command: `sh` (the default), `bash`, `pwsh`, `powershell` or `cmd`. All but `cmd` stop at the first command that fails; one that is not on the machine fails the step saying so. In a stage with `container`, `sh` or `bash` | `shell` |
| `{ sh = "echo $(VERSAO)", expand = true }` | `$(NOME)` becomes the value of the variable before the command runs, as Azure Pipelines does; what is no variable stays as written, so `$(date)` is still the shell's. In `docker/docker-build` and `docker/docker-push` it is the image, the folder, the file and the arguments that are filled | `shell`, `docker` |
| `{ cargo = "clippy -p site -- -D warnings" }` | `cargo` with each diagnostic in the log and in an attachment | `cargo` |
| `{ uses = "plugin/passo", with = { … } }` | a step of any plugin, by its name and kind | the plugin named |

A command runs in the build's folder, with the build's variables and the few basic ones of the
machine (`PATH`, `HOME`), nothing else of the server's environment. Each line it writes goes to
the log as it comes. It ends well with code 0.

### Unstable

What Jenkins's `unstable()` does: a step that ran, but says something it checks is not right. A
`sh` with `unstable = [3]` (on the step, or on its stage for every `sh` of it) that ends with 3
(with `unstable = true`, with any code that is not 0):

- writes in the log `o comando terminou com o código 3: o build fica instável e segue`;
- lets the next steps run, as if it had passed;
- leaves the build **instável** at its end, with the reason, unless a later step fails it.

An unstable build is yellow in the panel, sends `failure` with the description `instável: …` to
GitHub and Azure DevOps (as Jenkins sends `UNSTABLE`), says `instável` in notices, and makes
`rpw rodar JOB --esperar` end with 7. The codes go from 1 to 255.

The steps of the plugins that come with Raven Pennyworth:

| `uses` | `with` | What it does |
|---|---|---|
| `docker/docker-build` | `tag` (required, one or a list), `context`, `file`, `build_args`, `pull`, `args` (a list of more words of `docker build`, as `["--target", "final"]`), `push`, `credential` | builds an image, logged in with a credential `registry` that never touches the machine's configuration; `push = true` sends it too |
| `docker/docker-push` | `image` (required, one or a list), `credential` | sends images already built |
| `docker/compose` | `file`, `services`, `action` (`up` unless said), `wait` (`true` unless said), `pull` | brings the services of the tests up and waits for each to be healthy; the `container` steps after it reach them by name (`db:5432`) |
| `kubernetes/kubectl` | `namespace`, `context` (both required), `apply`, `rollout`, `args`, `credential` | applies manifests and waits for the rollout, saying why a stuck one is stuck |

Whatever a plugin of Docker or Kubernetes starts in a build is removed at its end, however it
ends.

### A variable for the next steps

A command gives a variable to the steps after it by writing a line the server reads, the one Azure
Pipelines uses:

```toml
[[stages]]
name = "Versão"
steps = [
  'echo "##vso[task.setvariable variable=VERSAO]$(git describe --tags)"',
  'echo "publicando $VERSAO"',
]
```

- The variable reaches the next steps **of the same stage**, in their environment, also of a step in
  a container. `.` and spaces in its name become `_`, and the letters become capital
  (`app.versao` is `APP_VERSAO`).
- `##vso[task.setvariable variable=SENHA;issecret=true]…` gives a secret: from that line on, the
  log shows `****` in place of the value. `##vso[task.setsecret]valor` hides a value and gives no
  variable. A value of one or two characters is not hidden, because it would cover half the log.
- `##vso[task.logissue type=error]…` and `type=warning` go to the log as `erro:` and `aviso:`.
- The value is kept beside the build's folder, readable only by its owner, and goes when the build
  ends; a build that goes on after the server restarts still has it.
- A line with any other `##vso[…]` goes to the log as it came.

### Credentials in a step

What Jenkins's `withCredentials` does: a command gets a secret of the vault (see
[Running the server](operations.md#secrets)) as a variable, and the secret is never in the
repository nor in the job.

```toml
[[stages]]
name = "Publica"
credentials = { NPM_TOKEN = "npm-appogi", GH_USER = "github-alexkads:user", GH_TOKEN = "github-alexkads:password" }
steps = [
  'npm publish',
  { sh = 'kubectl apply -f k8s/', credentials = { KUBECONFIG = { file = "kube-producao" } } },
]
```

| Value | The variable gets |
|---|---|
| `"nome"` | what the credential gives plugins: the token of a `token`, `user:password` of a `user-password`, the key of an `ssh-key`, the content of an `arquivo` |
| `"nome:campo"` | one field of it: `:user`, `:password`, `:passphrase` |
| `{ file = "nome" }` | the path of a file with the value, readable only by its owner, named as the variable (or `name = ".npmrc"`) |

- The value is read when the step starts and goes only into the environment of that command,
  never into its words, which anyone on the machine reads with `ps`.
- The log shows `****` in place of the value and of every value the credential hides (the
  password inside `user:password`, each line of a key or a file).
- A file goes beside the build's folder (`<pasta>.segredos/`), never in it, so `artifacts` or a
  kept folder never have it. It is removed when the step ends, failed or cancelled too, and the
  core removes what is left when the build ends.
- On an agent, the value comes from the server, which writes each read in the audit.
- A credential that is not in the vault fails the step saying which.

## `[post]`

| Key | Runs when |
|---|---|
| `always` | at the end of every build |
| `success` | when every step passed |
| `failure` | when a step failed |

They are lists of steps, as in a stage. A post step that fails is said in the log and does not
change how the build ended.

## `artifacts` and `junit`

They go at the top of the file, before `[pipeline]`.

- **`artifacts`**: the files the patterns find (`*`, `**`, `?`), kept with the build and given back
  by `GET /api/ci/artifacts?job=&number=` and by `rpw evidencia`. `relatorio/**` is every
  file under `relatorio`, as in Jenkins's `archiveArtifacts`. A pattern that finds nothing is
  said in the log; nothing outside the build's folder is taken.
- **`junit`**: the JUnit XML files of the tests (Maven Surefire, pytest, nextest, the end-to-end
  runner of RavenRS). The build keeps the counts and the names of what failed; the job keeps the
  trend.

A pipeline with a step `cargo` keeps the diagnostics of the compiler too, as the attachment
`cargo-diagnostics.json`: nothing to say for that.

## What a step measures

With `metrics = true` at the top of the file, the build keeps what its steps measure: how long something
took, a temperature, the result of a benchmark. A step says it in one of two ways:

```toml
metrics = true

[[stages]]
name = "Medir"
steps = [
  'echo "::metrica build_s=203 s"',
  """echo '{ "temp_max_c": 100 }' > "$RPW_METRICAS" """,
]
```

- **A line of its output**, `::metrica name=value [unit]`. The line does not go to the log; `métrica build_s =
  203 s` goes in its place.
- **The file `$RPW_METRICAS`**, one for each step: a JSON object of names and values, read when the build ends.

A name has only `a-z`, `0-9` and `_`, and a value is a number or a short text. Any other is refused in the log
or in the attachment, with the reason, and not kept. The last value said of a name is the one that stays.

They are kept as the attachment `metricas.json`. `rpw resumo JOB N` shows them under "Métricas", and
`rpw resumo JOB N --format json` brings them in `metricas`. To compare builds, read that JSON from a script of
your own. The metrics of `/metrics` are of the server, and are another thing ([operations](operations.md)).

## When the file is wrong

The whole file is read before anything runs, and every error is said at once, each with its line:

```text
linha 12: um estágio não tem o campo step; os campos são: name, steps, parallel, fail_fast, needs, when, env, timeout, retry, lock, nice, container, credentials, unstable
linha 18: timeout: não entendi a duração "dez minutos"; use 30s, 10m, 1h30m ou 500ms
linha 25: já há um estágio chamado Build
```

A build of a pipeline that names a step whose plugin is switched off is refused with
`falta o plugin X`, before any step runs. The editor of the pipeline in the panel shows the same
errors on their lines as you type.

## Reading the pipeline from the repository

A job can keep its pipeline itself (`pipeline = """…"""`), or read it from the repository it
builds, so the pipeline changes with the code and nothing is applied on the server again. This
is Jenkins's "Pipeline script from SCM". Both kinds of job read it with plain `git`, on any
server `git clone` reaches: GitHub, Azure DevOps, Gitea, a mirror on the machine, a private
repository with the job's credential.

**A job of one branch** says where the file is in its settings:

```toml
[[jobs]]
name = "loja/main"
settings = { pipeline_from = "scm", scm = { id = "git", url = "https://git.exemplo/loja.git", credential = "git-loja", file = "Jenkinsfile" } }
```

- When a build is asked for, the core reads the file at the tip of the branch the build fetches
  (`scm.reference`, else the last part of the job's name: `main`) and keeps that pipeline with
  the build, so a rerun does the same.
- `file` is optional: without it, the first file of the job's format (`.rpw.toml`).
- The format comes from the file's name: `Jenkinsfile` is read by `format-jenkinsfile`,
  `azure-pipelines.yml` by `format-azure-pipelines`, and `.rpw.toml` by `format-toml`.
- The log of the build says it: `pipeline: Jenkinsfile do repositório, em main no commit …`. If
  the branch moves between the request and the build, the log says that the pipeline is of one
  commit and the code of another.
- A file the branch does not have refuses the build with `o repositório não tem … em main`.

**A job of many branches** over plain git says `branches = { id = "git" }`:

```toml
settings = { branches = { id = "git", branches = ["main", "release/*"] }, scm = { id = "git", url = "https://git.exemplo/loja.git", credential = "git-loja" } }
```

- The scan lists the branches with `git ls-remote` and keeps one job per branch, each with the
  file of its own branch. The address and the credential come from `scm` unless `branches` says
  its own.
- `branches` takes the same patterns as the source `github`: a name, or a prefix ending in `*`;
  `main` when it says none.
- `pull_requests = true` takes the `refs/pull/N/head` the server publishes (GitHub, Gitea) as
  jobs `PR-N`. A ref does not say which branch the pull request goes into, so its target is
  `target`, or the first branch named without `*`. The source `github` knows the target of each
  one and leaves out forks: prefer it for a repository on GitHub with pull requests.
- **A pull request with no file of its own runs its target's**, on any source, as the merge it is
  built from would, and as Jenkins reads the `Jenkinsfile` of the merge: a pull request opened
  before the repository had a `.rpw.toml` runs the pipeline of the branch it goes into
  (#958). One with a file keeps its own. With `scm = { merge_onto_target = false }` the pull
  request is built alone, so only its own file counts, and with none it runs the model's pipeline.
- The plugin `git` keeps one bare repository per address in its folder (`fontes/`), and fetches
  into it only the commit of each branch (`--depth 1`). The credential travels in `git`'s
  environment, never in an argument nor in that folder.

## Where it comes from

- The reader: `crates/rpw-plugin-format-toml/src/read.rs`.
- The steps: the crates `rpw-plugin-shell`, `-cargo`, `-docker`, `-kubernetes` and `-lock`.
- The order of the stages: `build.rs` makes the flow and `gate.rs` has the nodes that decide, in
  the same folder.
- The variables between steps: `crates/rpw-plugin-api/src/build.rs` and `command.rs`.
- The examples run for real: `crates/rpw-plugin-format-toml/tests/toml.rs` and `ordem.rs`.
- The pipeline from the repository: `crates/rpw-core/src/multibranch.rs` and
  `crates/rpw-plugin-git/src/branches.rs`, tested in
  `crates/rpw-plugin-git/tests/pipeline_do_repositorio.rs`.
