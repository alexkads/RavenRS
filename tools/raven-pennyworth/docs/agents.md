# Build agents

A build agent runs builds away from the server: on another machine, as another user, inside a
container. The server keeps what has to be in one place (the queue, the log, the attachments, the
status of each commit) and the agent does the work. This page explains what an agent does, how it
talks to the server, what happens when it falls, and how to set one up.

## What runs where

| The server | The agent |
|---|---|
| the queue and its leases (`ravenrs-flows-runtime`), the numbers of builds | the build's folder, in the agent's own folder |
| the log: every line goes through the server's log, which hides the server's secrets | the hooks of the plugins it switches on (`workspace-cleanup`, `lock`) |
| the attachments (`Ci::attach`) | fetching the code (`git`) |
| the status of the commit and the notices: the GitHub token never leaves the server | the steps, from the checkpoint of the queue |
| the retention, cancelling, the time limit | the post steps, the publishers (it reads the files and sends the bytes), `BuildScope::at_end` |

The life of a build is the same code on both sides: `Ci::run_order` with a `BuildSite`. The
server's site runs the steps in its queue; the agent's sends everything to the server.

The agent is one program, `rpw-agent`. It brings compiled in the plugins of steps, of
fetching code, of hooks and the publishers (`shell`, `git`, `lock`, `workspace-cleanup`,
`artifacts`, `junit`, `cargo`, `docker`, `kubernetes`), plus the external plugins of its folder
`plugins/`, all switched off. Each build switches on only the plugins it needs, with
the settings the server has for them, and they go off again when no build needs them. Built for
release, an agent connected and idle holds 15.6 MiB, and 16.3 MiB at the highest of a build
(resident memory, measured by `tools/raven-pennyworth/scripts/medir-memoria.sh` on 22/11/2026, macOS arm64;
see "Feito com RavenRS" in the [README](../README.md)). The agent of Jenkins holds 250 MB. Its goal
is 15 MB, and #916 looks at the difference.

## How it talks to the server

The agent connects out: nothing is open where it runs. It speaks HTTP to the routes under
`/api/ci/agentes/` and hears the server over Server-Sent Events.

| Route | What it does |
|---|---|
| `POST entrar` | the only one with no key: spends a token used once and gives a key `rvk_…` |
| `GET /api/live/agente-<name>` | the doorbell: `trabalho` (there may be a build for it) and `cancelar`; no data of a build goes here |
| `POST oi` | every 5 s: labels, executors free, the builds it runs and what each of their steps does, its memory and limits, and the load and the memory of its machine (#1215). The server renews their leases and answers which to cancel and which to forget |
| `POST pegar` | the next build for it: one of its own it lost when it fell, else the one due first its labels allow. It comes with the job's settings, the plugins it needs and the run's `Lease` (the checkpoint). An agent of a busy machine gets none, with the reason |
| `POST passos` | the steps it ran, in order: `Runtime::record`, which renews the lease and says whether it still holds the run |
| `POST log` | lines, with the agent's session and the place of the first one; the server drops what it has |
| `POST codigo` | the commit fetched: the commit's status goes pending, the notices hear the start |
| `POST anexo` | an attachment in parts of 2 MB, raw bytes |
| `POST desfecho` | how the steps ended: `Runtime::finish` |
| `POST fim` | post steps, publishers and hooks are done: status, notices, retention |
| `POST segredo` | a secret, only while it runs a build; every read goes to the audit |

`GET /api/ci/agents` lists the agents for anyone signed in, and the topic `agentes` of the live
channel tells how each one is as it changes: events `agent` with `{name, state, labels, busy}`,
`state` being `conectado`, `sumido` or `removido`.

### What a launcher gives the agent

The contract is `rpw_plugin_api::AgentArgs`, the same for every launcher (local, SSH,
container, pod): the words `--servidor URL --nome NOME --rotulos a,b --executores N --pasta DIR`
(`AgentArgs::to_args`) and the token used once in `RPW_AGENT_TOKEN` (`AgentArgs::env`), never
on a command line. A person starting an agent by hand may say `--token T`; `agent-remote` says
`--token -`, and the agent reads it from its input. The agent's own words (its limits) come after
those of the contract, and the agent takes them apart before it reads the contract, which stays
strict: a word mistyped is refused. Limits are the agent's own business; in a container or a pod,
the container holds them. The token is needed only the first time
(`AgentArgs::token` is optional): an agent that keeps its key comes back with it, and one with
neither a token nor a key refuses to start, saying so. It connects by itself, and never leaves by itself: the server calls
`LaunchedAgent::stop`.

## How a job picks its agent

```toml
[pipeline]
agent = { label = "linux" }   # or "any", { docker = {} }, { docker = { image = "minha-imagem" } }
```

- With `requires`, only a machine that has it all takes the build: see
  [`agent`](pipeline.md#agent-what-the-machine-has-to-have).
- With a label, the build leaves the queue only for an agent with that label. The server's own
  executors never take it.
- With `"any"`, or no `agent`, any agent takes it, or an executor of the server. `rpw servir
  --executores 0` leaves every build to the agents.
- When no agent connected has the label, the server looks for a **template** with the label and
  asks its launcher to bring an agent up, with a token used once. An agent a template brought up
  that stays idle past the template's time is taken down.
- `{ docker = {…} }` and `{ kubernetes = {…} }` name a launcher themselves: it brings up an agent
  for that build only, with the label `build:<job>#<number>`, taken down when the build ends,
  with its key revoked and its name out of the list.
- An agent brought up for a build that dies before coming in says why in the build's log (its
  exit code and last lines): `o agente docker-3-ab12cd não subiu (tentativa 1 de 3): o contêiner
  saiu com o código 1: … GLIBC_2.44 not found`. After 3 in a row (`tentativas` in the launcher's
  settings) the build ends as failed with that reason, instead of waiting in the queue.

- Of the agents that may take it, the one of the **least loaded** machine gets it, and only a
  machine that is idle: see [Where a build goes](#where-a-build-goes).

```text
rpw agentes modelo local --lancador agent-local --rotulos local,linux --executores 2 --ocioso 10
rpw agentes modelos
```

## Where a build goes

Each agent tells the server, with its hello of every 5 s, how busy its machine is: the load of the
last minute and of the last five, the CPUs, and the memory free. It reads them from the system
(`ravenrs_metrics::MachineSampler`), with no process started. Windows keeps no load: there, the part
of the CPU in use stands for it.

A machine is **idle** when all three are true:

| What | Unless said | The option |
|---|---|---|
| its load, divided by its CPUs, is under the limit | `0.7` | `rpw-agent --max-load 0.7` |
| more than this much of its memory is free | `15%` | `rpw-agent --min-free-memory 15%` (or a size, `4G`) |
| one of its executors is free | | `--executores` |

- **The least loaded first.** A build that waits is offered to the idle agent of the lowest load for
  each CPU (with the same load, the most memory free). One that does not take it in 10 s loses its
  turn, and the next one is told.
- **A busy machine stays connected.** It announces no free executor and says why, and takes builds
  again when the load falls, with no one asking. The builds it already has go on.
- **An urgent build still comes** (#1438). A machine that is busy only by its load, with its memory as its rule
  asks, takes a build of higher priority than every build it runs, when all of them give the CPU
  ([Priority while builds run](#priority-while-builds-run)). Busy by its memory, it takes none.
- **A build that waits says for what**, on the panel, in `rpw status`, in `rpw rodar --esperar` and in
  the MCP: `esperando máquina ociosa: mac carga 4,6/CPU, fedora sem executor livre`.
- `--max-load off` and `--min-free-memory off` switch each rule off. In the settings of a template
  they are `max_load` and `min_free_memory`, for the agents it brings up.
- **The server's own executors follow no rule**: whoever sets `--executores` says how many builds
  that machine bears. With a fleet, `rpw servir --executores 0` leaves every build to the agents.
- Two agents on one machine are one machine to the server when both are started with the same
  `--machine NAME`. Without it, the machine has the name of the agent.

`rpw machines` shows them, and `rpw machines check` tries each machine of the templates: whether its
SSH answers, the version of its `rpw-agent` against the server's, and whether it reaches the server:

```text
$ rpw machines
MÁQUINA  SITUAÇÃO       CARGA                    MEMÓRIA LIVRE      EXECUTORES     VERSÃO
fedora   ociosa         carga 0,10/CPU (8 CPUs)  9,1 GB de 15,5 GB  1 de 2 livres  0.1.21
  apps/site #12: confere o login (testes · cargo test)
mac      carga 4,6/CPU  carga 4,6/CPU (10 CPUs)  5,2 GB de 16,0 GB  0 de 1 livres  0.1.21
```

A machine that said nothing for 30 s stays in the list as `sem resposta há 42 s`, with the builds it
held and how much of the [grace time](#when-an-agent-falls) is left. The server keeps the last hour
of each machine in memory (the tool `machine` of the MCP, `GET /api/ci/machine?name=`), and each build
keeps the machine it ran on, with its load at the start and at the highest.

## Redistributing the queue

An idle machine is not always the one where a build ends first: a slower one with the cache warm may
beat it, and a queue may be shorter next door. For each build that waits, the server works out **when it
would end on each machine** that can run it, and says it or does it (#1216):

```text
rpw servir --redistribute suggest      # unless said; the mode chosen on the panel is kept and counts over it
```

| Mode | What it does |
|---|---|
| `off` | nothing is worked out; a build goes to the first idle machine that has what its job requires |
| `suggest` | a build stays where it was asked, and says where it would end sooner: `sugestão: oficina, termina ~6 min antes` |
| `act` | it goes there |

### How the end is worked out

```text
end = what is ahead of it + getting ready + its steps × how this machine compares
```

- **What is ahead** is what the builds there still need, by their own history, and the builds before it
  in the queue.
- **Its steps** take what they took in the last builds of the job that passed on that machine. A machine
  that never ran the job gets the time of the others, corrected by the speed of its CPU, which each agent
  measures when it starts.
- **Getting ready** is the folder and the code, and is shorter where the cache is warm. `rpw-agent --warm
  PATH` says which folders are the cache of a machine; one written in the last day is warm.
- **The CPU in use** makes it longer, and **memory** can rule a machine out: one with less free than the
  highest the job ever used and 20% more is left out, as `memória: precisa ~6,0 GB, livre 3,1 GB`.

The server keeps each forecast with how long the build really took. `rpw machines` shows the mean error of
each machine, and one wrong by more than 50% on average goes back to only being suggested, with a line in
the log of the server, until it is right again.

### What never happens

- A build that has started is not moved, nor one whose job says `pin`.
- A build changes machine twice at most, with 60 s between, and only for a gain of 20% **and** a minute.
  A job changes those numbers in [`[placement]`](pipeline.md#placement).
- A machine out of the fleet is never a candidate: only agents that came in with a token are.
- A build with a path of one machine stays there, and says why. A parameter of the type
  [`checkout`](pipeline.md#parameters) lets it go, when what is in the folder is published.

### Seeing it, and having the last word

`rpw status`, the tool `placement` of the MCP and `GET /api/ci/placement?job=&number=` say where a build
goes, when it would end on each machine, which were ruled out and why, and who decided: the server
(`padrão`), the job (`job: local-first`), its script (`gancho decide`) or the request
(`pedido: --on oficina`).

```text
rpw rodar ravenrs/pr --param PASTA=/home/eu/ravenrs --on oficina      # that one, and no other
rpw rodar ravenrs/pr --param PASTA=/home/eu/ravenrs --placement stay  # where it was asked
```

`--on` is refused with the reason when that machine lacks what the job needs. It works in every mode. Only
an administrator changes the mode, which is of the server.

## Pausing, switching off and maintenance

A machine stays in the fleet and takes no build for a while (#1217):

```text
rpw machines pause oficina --for 30m --reason "atualizando o sistema"
rpw machines pause oficina --until 18:00
rpw machines off notebook --reason "em viagem"
rpw machines maintenance oficina
rpw machines resume oficina
```

| | Takes new builds | What runs there | Ends |
|---|---|---|---|
| `pause` | no | goes on | by itself, 7 days later at most |
| `off` | no | goes on | with `resume` |
| `maintenance` | no, and its load and memory go on being shown | goes on | with `resume`, or at the `--for` or `--until` it was given |
| `rpw drenar` | the **whole server** starts none | goes on | when the server comes back, for an upgrade |

- **It is of the machine**: every agent on it stops taking builds, and the server's own executors too, on
  the server's machine. A name of an agent stands for its machine.
- **A pause has an end.** Without `--for` or `--until`, or past 7 days, it is refused: what is meant then is
  `off`.
- **`--cancel-running`** cancels what runs there and asks for it again, from its start and under a new
  number, so it goes to another machine.
- **What waits says it**: `a máquina oficina está pausada até 15:30 (atualizando o sistema, alex)`. The
  redistribution sends nothing there, and takes elsewhere what was going.
- Only administrators do it. Each change goes to the audit, with who, until when and why, and to the live
  channel as the event `machine`. It is kept in the server's file, so it outlives a restart.
- The routes are `POST /api/ci/agents/{name}/pause` (`minutes`, `until_ms`, or `until` with an hour of the
  server's clock as `15:30`; `reason`, `cancel_running`), `/off`, `/maintenance` and `/resume`, and the tools
  of the MCP have the same names.

How it compares: pausing with an end that always comes is what Buildkite does, a comment and who did it is
TeamCity's, and letting what runs go on is Jenkins's. `pause` is the *cordon* of Kubernetes, and
`--cancel-running` the *drain*.

### The page Máquinas

With the plugin `fleet` on, the menu of the panel has the page **Máquinas**: a card for each machine with its
state, what it runs now and the last line of its log, who waits for it, its CPU, memory, disk and load, the
last hour, how its day went and its next pause. One that went away by itself is red and says since when. The
page changes by itself with the events `machine` and `build`, and every ten seconds for the load.

- The menu of a card pauses it at once for half an hour (and offers to undo), pauses it until an hour with a
  reason, puts it in maintenance, switches it off and puts it back. Switching off says which jobs run nowhere
  else. Who does not administer sees no action, and the routes refuse them (403).
- **Pausas marcadas** shows the lines of `schedule` below, switches each on and off and marks new ones.
- **Adicionar máquina** has three ways: a click on a machine of the tailnet
  ([below](#a-machine-of-the-tailnet-that-stays)), a command with a token, or a template.
- Beside the clock, the icon of the panel says how many machines there are and how many are stopped, and on
  the server's own computer it pauses it for half an hour.

The cards are `GET /api/ci/fleet/cards`. With the plugin off the page goes away, and a machine somebody
stopped stays stopped.

### Times that repeat

The plugin `fleet` puts a machine in maintenance by itself, every night or on some days of the week. Its
setting `schedule` has one time a line: the machine, from when to when, the days if not all, and what for.

```text
oficina 23:00-07:00 bateria noturna
notebook 08:00-18:00 seg-sex em uso
```

The hours are of the server's machine. A time that ends before it starts goes on to the next day, and its
day is the one it starts on. Each time begins once: a machine somebody put back in the middle of it stays
back, and one somebody had stopped is left as it was. `GET /api/ci/fleet/schedule` says what comes next.
With the plugin off, no new time begins, and a machine already stopped stays so until its end.

## How an agent gets in

1. A **token used once**: 32 random bytes, kept only as their SHA-256, for 10 minutes, for one
   name. A launcher gets one in `LaunchRequest::token`; for an agent installed by hand,
   `rpw agentes token linux-1 --rotulos linux` prints one, and so does "Com um token", in
   "Adicionar máquina" of the panel (`POST /api/ci/agents/token`, for administrators), with the
   command to run on the agent's machine.
2. `POST entrar` spends it, whatever comes of the try, and makes the agent a key of
   `ravenrs-app-server` for the user `agente:linux-1`, whose only role, `Agentes`
   (`rpw_plugin_api::ROLE_AGENT`), opens the routes of agents and nothing else (not the
   credentials, not the jobs to change).
3. The agent keeps the key in the file `chave` of its folder, readable only by its owner, and comes
   back with it after it falls. `rpw agentes remover linux-1` revokes it.

The first person of the server has to exist before any agent gets in: the first user made is the
administrator, and an agent never is.

```text
# on the server
rpw agentes token linux-1 --rotulos linux,x64 --executores 2
# on the agent's machine
RPW_AGENT_TOKEN=rva_… rpw-agent --servidor https://ci.local \
    --nome linux-1 --rotulos linux,x64 --executores 2 --pasta /var/lib/rpw-agente
```

To stay on the machine, as a service of its user that comes up with it, the same words go after
`servico instalar` (#1217):

```text
RPW_AGENT_TOKEN=rva_… rpw-agent servico instalar --servidor https://ci.local --nome linux-1
rpw-agent servico ver --nome linux-1
rpw-agent servico remover --nome linux-1
```

It gets in first, so the file of the service has no token, only the folder with the key
(`~/rpw-agente/<nome>` unless `--pasta`). It is a unit of `systemctl --user`, an agent of launchd or a task of
Windows; on Linux, `loginctl enable-linger` lets it run with nobody signed in. Installing again takes the
binary, the options and the `PATH` of now.

**The `PATH`** of whoever installs goes in the file of the service (#1266): an agent of launchd, or a
unit of `systemctl --user`, is born with the system's minimal one and would not see `~/.cargo/bin`,
`/opt/homebrew/bin` and the like, so the server would not know the machine builds Rust or Node. Only
folders that exist, by absolute path, go in; `--path LISTA` says another (one with no folder that
exists is refused with 2). No other variable goes in the file, the token least of all. `servico ver`
shows the `PATH` kept and the tools found in it. `rpw servico instalar`, of the server, does not keep
one yet.

## When an agent is told to stop

The first `SIGTERM` (or Ctrl+C) of `rpw-agent` (#1153): it takes no build more, lets the steps
running end, sends their log and result to the server, and then goes by itself. `systemctl --user
stop` of an agent in the middle of a step leaves the build passed or failed, never "rodando". A
second `SIGTERM` stops it at once. While the server drains (`rpw drenar`), an agent takes no new
build either, and still gets back the ones it held before it fell.

## When an agent falls

The builds of an agent are held in the queue by the worker `agente/<name>`. While it says hello,
the server renews their leases. When it goes quiet, the server goes on renewing them for the
**grace time** (`rpw servir --tolerancia-agente 300`, 5 minutes unless said), so no one else
takes them.

- **The network fell, the agent lives.** Its steps go on. What has to reach the server (steps,
  lines, the commit) waits in the build's outbox and goes again, in order, after a wait that grows
  from half a second to ten. The server drops the lines it has by the agent's session and the
  place of each one, so the log has every line once.
- **The process died and came back.** It comes back with its key, in a new session. `pegar` gives
  it the builds it held, with the checkpoint of the queue. It resumes each one with `Lease::run`:
  the steps that ended do not run again, and the step that was running is asked
  (`NodeKind::reconcile`) whether its call happened. A command (`sh`) says it did not, and runs
  again **from its start**, in the folder that kept what it wrote: a script has to bear running
  twice, as a stage that Jenkins resumes does. The note beside the folder (`<number>.estado`) says the code
  was fetched, so it is not fetched again, and the log says the build was resumed.
- **The lines the dead process had not sent** are not lost (#966). Each line is written to a
  journal beside the folder (`<number>.saida`, one JSON per line, no `fsync`) before it waits, and
  a mark each time the server takes some. The agent that takes the build up again sends what never
  arrived, under the old session and at the old place, before anything else, and the log says
  `N linhas que o agente não tinha mandado antes de cair chegaram agora`. The server keeps how
  many lines it has of each session in its file (`ci_agent_log_marks`), so a line sent again after
  the server restarted is not written twice either. A journal cut in the middle of a line is read
  up to its last whole line, and the log says the last one was lost. The journal starts over small
  each time every line arrived, and goes with the folder when the build ends or is forgotten.
- **It did not come back.** Past the grace time the server ends the build as interrupted
  (`BuildStatus::Interrupted`, not cancelled: no one cancelled it, and no step failed), with the
  status `error` on its commit and the notices, and writes in the log which agent went quiet and how long
  ago. When the agent comes back later, its hello is answered with the build to forget: it stops
  what it runs of it and removes the folder.
- **The build never reached it** (#1374). The server gives a build when it answers `pegar`; when
  that answer is lost (the server took too long under load, and the agent's call ran out of time),
  the queue says the agent holds a build the agent never saw. The agent goes on saying hello, so
  the grace never runs out. Each hello names the builds the agent runs: a build given to it that
  its hellos leave out for 30 s, and in two hellos past that, **goes back to the queue** for any
  agent, and the log says `o agente X não disse que recebeu o build em N s`. One somebody asked to
  cancel meanwhile ends cancelled. An agent that came back as a new process and does not take its
  builds back (its executors are busy) leaves them the same way.
- **Cancelling a build its agent does not run** ends it at once, with no wait for the agent: when
  its agent is connected, past the 30 s, and its hellos leave the build out. The executor is free
  for the next build.

## The launchers

### On the same machine: `agent-local`

The plugin `agent-local` brings the agent up on the server's machine, as another user when the
template says one. The server can then run with `--executores 0`, and a build reads none of the
server's files.

```text
rpw agentes modelo local --lancador agent-local --rotulos local --executores 2 \
    --config '{"usuario": "ci", "nucleos": 4, "memoria": "8G", "disco": "50G"}'
rpw servir --executores 0
```

- `programa`: the agent's program; by default `rpw-agent` beside `rpw`.
- `pasta`: where each agent gets a folder of its own, `<pasta>/<name>`; by default
  `agentes/<name>` in the server's folder of data. With `usuario` it has to be said, a folder that
  user writes in (`/var/lib/rpw-agente`, say): the agent makes its folder there and keeps its
  key in it, and the server's folder of data is not that user's to write in.
- `usuario`: the user it runs as. As root, the server switches the user of the child itself. As
  anyone else, it runs `sudo -n -u <user> --`, which fails at once, saying so, when sudo has no
  rule for it. The token goes on the agent's input (`--token -`), not in its environment, which
  `sudo` would write to the journal of the system. A rule that lets the server's user run the
  agent as `ci`:

  ```text
  rpw ALL=(ci) NOPASSWD: /usr/bin/rpw-agent
  ```

  The service of the RPM runs with `NoNewPrivileges=true`, and with it `sudo` cannot switch the
  user: the launch is refused saying so. To have agents of another user, the RPM brings a drop-in
  that switches it off, and the private `/tmp` with it:

  ```bash
  sudo mkdir -p /etc/systemd/system/rpw.service.d
  sudo cp /usr/share/rpw/agentes-de-outro-usuario.conf /etc/systemd/system/rpw.service.d/
  sudo systemctl daemon-reload && sudo systemctl restart rpw
  ```

  ```ini
  [Service]
  NoNewPrivileges=false
  PrivateTmp=false
  ```

  Why `PrivateTmp=false`: see [What a build leaves behind](#what-a-build-leaves-behind).

  On Windows a user of its own is not done yet, and the launch is refused saying so.

### In a container: `docker`

`agent = { docker = {} }` runs the build in a container of its own, with the agent in it.

- **The image** is `rpw-agente:latest`, the agent's own: Fedora with the RPM of Raven Pennyworth, `git`
  (the agent fetches the code) and the user `agente`, not root. Make it on the machine of the
  docker the server uses, after `pacote/gerar-rpm.sh`:

  ```bash
  tools/raven-pennyworth/pacote/docker/gerar-imagem-agente.sh
  ```

  A build that needs more tools makes an image `FROM rpw-agente:latest` and names it:
  `{ docker = { image = "rpw-agente-node:24" } }`. Any other image needs `agent_binary`, a
  `rpw-agent` of Linux on the engine's machine built for the C library of that image: the
  agent of the RPM is built on Fedora 45 (glibc 2.44) and does not run on Debian 12 (2.36).
- **The way to the server.** The RPM's server listens on `127.0.0.1:8090`, which a container on
  docker's own network does not reach. On Linux the launcher then gives the container the host's
  network (`--network host`); on Docker Desktop it tells the agent `host.docker.internal` in place
  of `127.0.0.1`. A server that listens on another address keeps docker's network; `network = "…"`
  or `--network` in `args` choose one.
- **The access to the engine.** The user of the service (`rpw`) has to reach the engine.
  With Docker, that is the group `docker` (`sudo usermod -aG docker rpw`, then restart the
  service), **and the group `docker` is worth root on the machine**: whoever runs builds may then
  mount `/` in a container. Podman with no root, as the user `rpw`, does not give that: install
  `podman` and the plugin finds it when there is no `docker`.
- **Settings:** `image`, `agent_binary`, `network`, `args` (more words for `docker run`),
  `executors`, `timeout_s` (taken down past it) and `tentativas`.
- **When it dies**, the container is still there for its last words (it does not run with
  `--rm`), and it is removed right after. No container with the label `rpw.agent` outlives
  its build, passed, failed or cancelled.

### On another machine: `agent-remote`

The plugin `agent-remote` brings the agent up on another machine through SSH, and the agent
connects back to the server: only the SSH that is there already is used.

```text
rpw agentes modelo mac --lancador agent-remote --rotulos mac \
    --config '{"host": "mac-mini.local", "usuario": "ci", "programa": "/opt/raven/rpw-agent"}'
```

- `host`, `usuario`, `porta`: where to.
- `programa`, `pasta`: the agent's program and folder there.
- `chave`: the name of a credential `ssh-key` of the vault; without it, the server's user's own
  keys. The key goes to a file readable only by its owner and is removed when the agent stops.
- `ssh`: the program; `ssh` by default, which Linux, macOS and Windows 10+ have.
- `sistema`: the shell of the other machine, `posix` (the default) or `windows` (#906).

**A machine with Windows.** The OpenSSH server of Windows runs the command in `cmd.exe` (or in the
shell its `DefaultShell` says), which reads no single quotes. With `sistema = "windows"`, each word
goes in double quotes with a `"` inside it doubled, the program is `rpw-agent.exe` in the
`PATH`, and the folder is `%USERPROFILE%\rpw-agente\<nome>`, unless the template says them:

```text
rpw agentes modelo win --lancador agent-remote --rotulos windows \
    --config '{"host": "win11", "usuario": "ci", "sistema": "windows", "programa": "C:\\raven\\rpw-agent.exe"}'
```

Leave `DefaultShell` as `cmd.exe`: a machine whose `DefaultShell` is PowerShell reads the line with
other rules. The tests run the line through a fake `ssh` that reads it as `cmd` does; a Windows of
verdade is checked by hand before a release.

### A fleet through Tailscale

One server and several machines: the builds go to the one that is idle (#1215). What each machine
needs is `rpw-agent`, an SSH the server gets into, and a way back to the server. Tailscale gives the
last two to machines that are not on one network, and a name to each.

The template says the machines in `hosts`, in place of `host`:

```toml
# rpw.toml, applied with `rpw aplicar` or `rpw servir --config`
[[agent_templates]]
name = "frota"
labels = ["linux", "frota"]
launcher = "agent-remote"
max_agents = 3
settings = { hosts = ["fedora", "oficina"], defaults = { user = "ci" }, per_host = { oficina = { port = 2222 } } }
```

or, with the machines taken from the tailnet by their tag:

```toml
settings = { hosts = { tailscale = { tag = "tag:rpw" } }, defaults = { user = "ci", program = "/usr/bin/rpw-agent" } }
```

```text
rpw agentes modelo frota --lancador agent-remote --rotulos linux,frota \
    --config '{"hosts": {"tailscale": {"tag": "tag:rpw"}}, "defaults": {"user": "ci"}}'
rpw servir --executores 0 --url-agentes http://fedora.minha-tailnet.ts.net:8090
```

- **Each machine** takes `user`, `port`, `system`, `program`, `folder` and `key`: beside its name
  (`{ host = "win11.local", name = "win11", system = "windows" }`), in `per_host`, or in `defaults` for
  all of them. They are `usuario`, `porta`, `sistema`, `programa`, `pasta` and `chave` of a template of
  one machine.
- **Which one gets the agent.** When a build needs an agent of these labels and none is connected,
  the server asks the load of each machine over the same SSH, all at once, and the agent comes up on
  the least loaded one that is idle by `max_load`. It is named after the machine: `frota-fedora-ab12`.
  Each machine gets one agent at a time, up to `max_agents` in the template.
- **A machine that does not answer** in 5 s is skipped and left alone for 5 minutes, and the log of
  the server says so once: no build waits for it.
- **By the tag, and only by the tag.** `tailscale status --json` is read on the server, and only the
  machines online **with that tag** enter, at their MagicDNS name. There is no way to ask for every
  machine of the tailnet, so one that serves customers never gets an agent by mistake. **Never give
  the tag to a machine of production**: a build runs what the repository says, with all the CPU it
  finds. One with the tag and offline shows as `fora da tailnet`.
- **Without `tailscale`** in the `PATH` of the server, the template is refused saying so, by `rpw
  aplicar` and by `rpw validar`, and never read as an empty list. `rpw validar` looks at the `PATH` of
  the machine it runs on: to check a file that names the tailnet, run it where the server is. A
  `tailscale` outside the `PATH` is said with `program` beside `tag`.

To tag a machine, the tag has an owner in the policy of the tailnet, and the machine takes it:

```json
{ "tagOwners": { "tag:rpw": ["autogroup:admin"] } }
```

```bash
sudo tailscale up --advertise-tags=tag:rpw
```

**The agent goes away by itself.** With an idle time short in the template (`--ocioso 2`), a machine
is only used while there is something to build.

### A machine of the tailnet that stays

"Adicionar máquina › Pela Tailscale", on the page Máquinas, lists the machines of the tailnet **with the tag
`tag:rpw`** that have no agent yet, and "Instalar" puts one there to stay (#1217). A machine with no tag is
never on the list, whatever it is. The server gets in through `ssh`, looks for `rpw-agent`, copies its own
when there is none and the system is the same, and runs `rpw-agent servico instalar` there with a token on
its input. Each step shows as it goes, and leaving the page stops nothing.

The settings of the plugin `agent-remote` say how: `tag` (another one), `user`, `key` (a credential
`ssh-key`), `program` (the agent on the machines), `ssh` and `tailscale` (the programs on the server). On
Windows, use the way of the token. The routes are `GET` and `POST /api/ci/machines/new`, for administrators.

### Reading other servers

A team with more than one Raven Pennyworth sees all of them in one place. This one reads the others,
with a key of a reader of each, kept in the vault, and never changes anything there:

```toml
[[remote_servers]]
name = "oficina"
url = "http://oficina:8090"
key = "rpw-oficina"      # the credential of the kind token, with a key of the role Leitores
```

`GET /api/ci/fleet`, the tool `overview` of the MCP and `rpw ia` use it: the machines and the queue
of each server together. One that does not answer shows as `sem resposta`, with what it last said,
and holds nothing back: it is asked away from the request. A build is asked, cancelled or repeated
only at its own server.

### Settings of plugins that are the agent's own

A plugin that runs on the agent may need a path only the agent reaches: the folder of the locks of
`lock`, the `cargo` of its user. Said on the server, the server checks it against its own disk, and
a path of another user is refused there (#930). Said on the template, it goes to the agent only:

```text
rpw agentes modelo oficina --lancador agent-local --rotulos oficina \
    --config '{"usuario": "alexdasilva", "pasta": "/home/alexdasilva/oficina/agentes",
               "plugins": {"lock": {"dir": "/home/alexdasilva/oficina/travas"},
                           "cargo": {"program": "/home/alexdasilva/.cargo/bin/cargo"}}}'
```

The launcher gives it to the agent as `--plugins JSON`, and the agent puts it over the settings the
server sends with each build, key by key. The server keeps and checks only its own. For one lock
the scripts of the machine already use, `lock = { name, path }` on the stage says the file itself
([The pipeline](pipeline.md)).

## What a build leaves behind

Nothing a build starts outlives it, on the server or on an agent:

- **The processes of a step.** Each `sh` runs in a process group of its own. When the command
  ends, what it left running in the background (`sleep 600 &`, the server of `sccache` a
  `cargo build` started) is stopped at once, and the log names it: `o comando deixou 1
  processo(s) rodando (sccache); parados`. A step with `keep_daemons = true` keeps them, and the
  log says so. `cargo` and the steps of `docker` do the same.
- **The processes that detached.** A daemon leaves the group of its step on purpose (`setsid`): the one
  of Gradle stays for three hours with gigabytes of memory. At the end of the build, passed, failed, out of
  time or cancelled, the build stops them too (#964): see
  [How a build finds what detached](#how-a-build-finds-what-detached).
- **The containers and pods** of `docker` and `kubernetes`, by their label.
- **The folder** of the build and the secret files of its steps (`<pasta>.segredos`), at its end.
- **The folder of an agent a template brought up** (`<pasta>/<nome>`), when the server takes it
  down: idle, not connected in time, or its process gone (#938). `agent-local` removes it at once,
  and its log says how much it freed: `agente local-ab12: a pasta … saiu com ele (312 MB
  liberados)`. One the server cannot remove (another `usuario`, another machine) goes on a list of
  its template: the next agent of that template, the same user on the same machine, is told in the
  answer to its hello and removes each folder beside its own that nothing touched in the last two
  minutes and no process has as its directory, saying how much it freed.
  The list is kept in the server's file (#962): it outlives a restart, and a name leaves it only
  when an agent says, in its next hello, that the folder is gone. One it left because it was in use
  is told again. A name no agent of the template removed in 30 days is forgotten, and the server's
  log says so; deleting the template forgets its list, saying how many folders were left.

### How a build finds what detached

After the `post` steps, the publishers and the hooks, and before a lock of the build is let go, the server or
the agent looks for every process of the build that still runs. Each gets a `TERM`, up to 10 s to
end, and then a `KILL`. The log names each one:

```text
o build deixou java (pid 41230, 3,4 GB, vivo há 1h02min) rodando; encerrado
o build deixou 2 processo(s) vivo(s) (5,8 GB); encerrados
```

`rpw resumo`, `resumo.md`, the MCP (`leftovers`), the page of the build and the
[metrics](operations.md#watching-it) say the same. No process is chosen by its name. It is of the build when one of
these holds:

| How | Where | What it misses |
|---|---|---|
| it is in the cgroup of the build | Linux, when the system lets the agent make one | nothing |
| its environment has the mark of the build, `RPW_BUILD_COOKIE` | Linux and macOS | a program that cleaned its environment (`env -i`) |
| it was seen below a step while the steps ran: looked at five times a second in the first 3 s of a step, then once a second | macOS, and Linux with no cgroup | one that detached between two looks |

So the server, the agent, another build, another agent and whatever the person at the machine runs are left alone.

- **On Linux, the cgroup** is `rpw-build-…`, under the one of the agent, with no limit of its own: those of the
  agent still hold. It needs `Delegate=yes` in the service, which `rpw-agent servico instalar` and
  the RPM write since 0.1.28. With no such right (a container, a terminal), the log says `sem cgroup do build` and the
  mark is used. An agent or server that comes back after dying stops what is in the cgroups of the life before.
- **On macOS there is no cgroup**, and the system hides the environment of Apple's own programs (`/bin/sh`,
  `/bin/sleep`, `/usr/bin/perl`). Java, Node, Python and what Homebrew installs show theirs. What is not
  reached: one that cleaned its environment, or is Apple's, and detached between two looks; what
  `launchd` starts for the build (`open -a`, `launchctl`, `brew services`); a process of another user (`sudo`).
- **On Windows** nothing is looked for yet ([#1297](https://github.com/alexkads/RavenRS/issues/1297)).

**To keep them.** `keep_daemons = true` in `[pipeline]` leaves what detached running and only lists it
(`keep_daemons: o build deixou …`). `keep_daemons = true` in one `sh` takes what that step starts out of
the build: it goes on, in the group or out of it, and is not listed.

**A tool with a shared daemon.** With more than one executor, build B may use the Gradle daemon that build
A started, and loses it when A ends. In a pipeline, run Gradle with `--no-daemon` (or
`org.gradle.daemon=false`), or give each build its own `GRADLE_USER_HOME`.

What runs where, on the server of the RPM:

| What | Its user | Its mount namespace and `/tmp` | Its CPU priority |
|---|---|---|---|
| the server | `rpw` | the service's: a private `/tmp` (`PrivateTmp=true`) | `CPUWeight=50`, `IOWeight=50`: a smaller share of the machine, with the nice of the machine (0) |
| a build on the server's own executors | `rpw` | the service's | the server's |
| an agent of `agent-local` with no `usuario` | `rpw` | the service's | the server's |
| an agent of `agent-local` with `usuario` | that user, through `sudo` | the service's, unless the drop-in above switches `PrivateTmp` off | nice 0 |
| an agent of `agent-remote`, or one started by hand | its own | its machine's | its own |

The private `/tmp` matters when a tool of the machine keeps something there for everyone: the
server of `sccache` (port 4226) is one per user, shared by Jenkins, scripts and Raven Pennyworth. Started
by a build in the service's `/tmp`, it kept that `/tmp` after the service restarted, and every
user of `sccache` failed with `Failed to create temp dir` until `sccache --stop-server` (#931).
Now the step stops the server it started; and with the drop-in, a build sees the machine's `/tmp`,
as on a node of Jenkins.

The service used to say `Nice=10`, and every build inherited it: `nice -n 10` in a step gave 19,
and a test that checks its own priority failed where Jenkins passed. The weights protect the
machine by the cgroup instead, and a step sees the nice of the machine.

After `systemctl restart rpw`: the server and the agents of `agent-local` it started stop
(the agents are taken down with what they started); a build that was running is interrupted and
taken up again by the next agent of its label; nothing of it stays running. The folders of the
agents a template had brought up join its list when the server comes back, so the next agent of
the template removes them (#962).

## How much an agent runs at once

`rpw-agent --capacidade cpu=8,memoria=12G` (or `auto`) says how much of the machine its builds may take together
(#1162), as the [capacity of the server](operations.md#how-much-runs-at-once). The server only gives it the builds
that fit in what is left. Without `--executores`, it has as many executors as the cores of its capacity.

It also says, with its hello, the memory of the control group it is in, when a group above it has a limit: a build that
says its memory is not given to an agent whose group does not have it.

## Priority while builds run

A long build of low priority and a short, urgent one do not have to wait for each other (#1438). The machine that
runs both gives the long one a smaller share of the CPU while the short one runs, and gives it back after.

**Who goes in.** A build of higher priority than every build a machine runs goes in over the cores the capacity has
left, and over the load of the machine (`--max-load`), when every one of those builds gives the CPU: `yield = "yes"`,
what a [pipeline](pipeline.md#yield-who-gives-the-cpu-to-an-urgent-build) that says nothing is. It still needs a free
executor, and the memory it says it takes. And the machine has to have memory really free: what its agent measures
with each hello (free and reclaimable, no swap counted) has to cover what the build says it takes and a tenth of all
the memory of the machine besides. While a build gives the CPU, any other build that comes to that machine passes the
same measure, so a third one never comes with the memory short; it waits with `pouca memória livre para rodar ao lado
de quem cede a CPU: há …, e são precisos …`. A machine that does not say how much it has free takes nothing over what
it has left. With one build that is `yield = "no"` it goes in only if it fits; with one
that is `exclusive`, nothing goes in. The priority is the one of `rpw rodar --prioridade N`, of `priority` in a `cron`
or `poll` trigger, of `prioridade` in the `rodar` of the MCP, or of `POST /api/ci/priority` while the build waits.

**How the share goes down.** Where the steps run, on the server for its own executors and on each agent for its
builds, a build of lower priority that yields is lowered while one of higher priority runs beside it:

| System | How | What it needs |
|---|---|---|
| Linux | `cpu.weight` and `io.weight` of the cgroup of the build (`rpw-build-…`), from 100 to 10 | the cgroup of the service writable by its user: a unit with `Delegate=yes` (what `servico instalar` writes), or root. As it starts, the server or the agent moves itself to a cgroup one level down, `ravenrs-own`, so the builds beside it may have a weight |
| Linux, without that | `renice` of the processes of the build to 10, and back | the user must be able to bring a nice value back: root, or `LimitNICE=20` in the unit. Without it nothing is lowered: a share that could not be given back is not taken |
| macOS | the processes of the build go to the background band of the system (`taskpolicy -b`), and come back (`taskpolicy -B`) | nothing |
| Windows | not yet: the builds run side by side at the same priority | Job Objects (#1297) |

On the first two lines of Linux and on macOS a build keeps what its pipeline asked with `nice`. A server or an agent
that could not prepare the weights says so once as it starts (`sem peso de CPU por build (…)`), and a build that could
not be lowered says it in its log, and runs side by side all the same.

**The build that gives is never left without CPU.** The weight goes to 10, not to the least there is: with one
urgent build that wants every core, the long one still has about a tenth of them. And it gives for 30 minutes in a
row at most. Past them its whole share is back, with the urgent build still running beside it, and stays for 30
minutes more whoever comes; its log says `CPU de volta: cedeu por 30 min 00 s a …, que segue ao lado`. A build that
runs alone is not touched at all.

Measured on a Mac of 10 cores (`cargo test -p rpw-agent --test suite measures -- --ignored --nocapture`, three
runs): a loop of the shell in a build alone went 112% to 113% as fast as the same loop outside Raven Pennyworth at
the same time; while it gave the CPU to an urgent build that took all 10 cores, 4% to 10% of that; after the urgent
build ended, 106% to 117%. The urgent build started 0,1 s to 0,2 s after it was asked for. On Linux the weights of
the cgroup were not measured yet.

**What is kept.** Each period goes with the build that gave, as an attachment of kind `cedeu`
(`cedeu.json`: to whom, from when to when), and the summary says the sum: `cedeu a CPU por 42 s a site/publicar #2186`.

**An agent of an older version** says nothing of this in its hello, so the server never sends it a build over what it
has left. Update the agents with the server.

### A long job of the night that gives way

A battery of tests that takes hours is the case this was made for. As a script of the machine, outside the queue, it
holds a lock of the machine the whole night and loads it, so the short builds wait for an idle machine. As a job:

```toml
[pipeline]
description = "Bateria da noite: lint e testes do dev de cada repositório"
yield = "yes"
resources = { cpu = 6, memory = "5G" }
timeout = "8h"

[[stages]]
name = "loja"
needs = []
lock = { name = "oficina", path = "~/oficina/.trava-compilacao" }
steps = [
  { sh = "git fetch -q origin dev && git reset -q --hard FETCH_HEAD", dir = "repos/loja" },
  { sh = "make lint", dir = "repos/loja", timeout = "60m" },
  { sh = "make test", dir = "repos/loja", timeout = "60m" },
]

[[stages]]
name = "site"
needs = ["loja"]
when = { result = "always" }
lock = { name = "oficina", path = "~/oficina/.trava-compilacao" }
steps = [
  { sh = "git fetch -q origin dev && git reset -q --hard FETCH_HEAD", dir = "repos/site" },
  { sh = "npm ci --no-audit --no-fund", dir = "repos/site", timeout = "20m" },
  { sh = "npm run build", dir = "repos/site", timeout = "30m" },
]
```

and, in the `rpw.toml` of the server, the job with its hour and a priority under every other:

```toml
[[jobs]]
name = "oficina/bateria"
description = "Bateria da noite"
file = "pipelines/bateria.rpw.toml"
settings = { triggers = [{ id = "cron", schedule = "30 2 * * *", zone = "America/Sao_Paulo", priority = -10 }, { id = "api" }] }
```

- **One stage for each repository**, each holding the lock of the machine only while it runs: between two of them a
  build that waited for the lock gets it. `when = { result = "always" }` makes one repository that fails not stop the
  next.
- **`priority = -10`** puts it under every build asked with no priority, so each of them goes in beside it and gets
  the CPU; the builds of the night that are scheduled (`cron`) need no priority of their own.
- **No `nice`** in the steps: the share goes down only while somebody else needs the machine, and the battery ends
  sooner on a night when nobody does.
- A stage that measures time says `yield = "exclusive"`: the machine is only of that stage while it runs, and the rest
  of the job goes on sharing it.

## Limits

Each agent may have a limit of cores, memory and disk: `--nucleos 4 --memoria 8G --disco 50G`, or
`nucleos`, `memoria` and `disco` in a template's settings.

- **Cores.** The agent runs no more executors than its cores. Every step gets `RPW_NUCLEOS`,
  `CARGO_BUILD_JOBS` and `MAKEFLAGS=-jN`. On Linux the agent's cgroup gets `cpu.max`.
- **Memory.** On Linux the agent moves itself into a cgroup of its own, `rpw-agente-<name>`,
  under the one it is in, with `memory.max`: the system holds the limit. That needs the cgroup
  delegated to the agent's user (a systemd service with `Delegate=yes`) or root; without it the
  agent says so and goes on. On every system a watch measures the agent's tree of processes every
  2 s (`ravenrs_metrics::tree_rss_bytes`) and cancels the build that runs when it passes, saying
  "passou do limite de memória".
- **Disk.** The watch measures the folder of each build and cancels the one that passes, saying how
  much it took. An agent whose disk has less room than the minimum of `workspace-cleanup` takes no
  build.

```ini
# /etc/systemd/system/rpw-agent.service
[Service]
User=ci
Delegate=yes
ExecStart=/usr/local/bin/rpw-agent --servidor https://ci.local --nome linux-1 --memoria 8G
```
