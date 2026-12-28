# Running the server

This page is for whoever keeps a Raven Pennyworth server running: how to install it, where its data is,
who may do what, how its secrets are kept, how to watch it, how to update it, and what to look at
when something goes wrong.

## Installing

| How | When | What you get |
|---|---|---|
| **RPM** (Fedora): `sudo dnf install <url of the release>` | a Linux server | the service `rpw` as the user `rpw`, data in `/var/lib/rpw`, `127.0.0.1:8090`, the panel at `/painel/`, `MemoryMax=256M`. See "Install it" in the [README](../README.md) |
| **Container**: `tools/raven-pennyworth/pacote/docker` | trying a version on a machine that already runs something else | the same RPM in a clean Fedora, its data in a volume, `127.0.0.1:8090`, 256 MB |
| **Installer**: `install.cmd`, then `rpw servico instalar` | macOS, Windows, or a Linux without the RPM | the binary of the user, and the server as a service of systemd, launchd or the Task Scheduler |
| **From the repository**: `cargo run --manifest-path tools/raven-pennyworth/Cargo.toml -p rpw -- servir` | developing Raven Pennyworth | everything in `~/.rpw` unless `--dados` says |

The server listens on one address (`--endereco`), on the loopback unless told otherwise. To reach
it from other machines, put it behind what already publishes services there (a reverse proxy, a
`tailscale serve`) rather than opening the port: the server speaks plain HTTP.

## The folder of data

Everything of a server is in one folder: `--dados`, else `RPW_HOME`, else the user's home when
it is itself a folder of data (it has a `rpw.sqlite`, as `/var/lib/rpw` for the user
`rpw` of the RPM), else `~/.rpw`. A command that makes a folder of data that was not there
says so on its error output, `pasta de dados nova em …`, so a command pointed at the wrong folder
shows at once (#952):

| Path | What it holds | Kept? |
|---|---|---|
| `rpw.sqlite` | jobs, builds, logs, the queue, the bytes of the attachments, the audit | yes |
| `usuarios.sqlite` | people, their roles, their keys, the devices they stay signed in on | yes |
| `primeiro-acesso` | the code of the first access, while nobody did it | no |
| `cofre/`, `cofre.chave` | the sealed credentials and the key that opens them | yes, the key apart (see below) |
| `dados-dos-plugins/<plugin>/` | each plugin's own files and its `plugin.sqlite` | yes, except `cargo/targets`, which compiles again |
| `plugins/` | the external plugins installed | yes |
| `espacos/` | the folder of each build running | no: each one is removed at the end of its build |
| `logs/` | the output of the service, when launchd or the installer keeps it | as long as you want |

### Backup and restore

```bash
rpw --dados /var/lib/rpw backup criar                 # with the server running
rpw --dados /var/lib/rpw backup ver PASTA              # what it holds, checked
sudo systemctl stop rpw
sudo -u rpw rpw --dados /var/lib/rpw backup restaurar PASTA
sudo systemctl start rpw
```

- **A backup** (`backup criar [PASTA]`, in `backups/rpw-<data>` of the folder of data unless
  said) copies each database with `VACUUM INTO`, consistent even with a build writing, checked and
  stamped with the version; the vault, the people and the data of the plugins as files. It leaves
  out what comes back by itself: `espacos/`, the repositories of `git`, the locks of `lock`, the
  journals of SQLite, and what `install.cmd` keeps at the root when the folder of data is also
  its `RPW_CASA`: `target/`, `fonte/`, `fonte.tar.gz`, `anterior/` and the `.app`.
  `rpw-backup.json` lists each file with its size. A file that disappears during the copy (a
  build writing) is named at the end and in `faltaram`, and the backup still finishes; a database
  that cannot be read fails it, and the partial folder is removed.
- **The key of the vault** goes in only with `--com-chave`: a backup with it opens every
  credential. Without it, keep `cofre.chave` apart (a password manager); restoring a backup with no
  key on a new machine needs that file, or `RPW_CHAVE`.
- **Restoring** checks the backup first, is refused while a server uses the folder, moves what is
  there to `antes-da-restauracao-<quando>/`, and only then puts the backup in place. A backup with
  no key leaves the key that is there.
- **What stays out** however it is asked: a `cofre.chave` deeper than the root (it opens another
  folder of data), and a folder `.rpw` inside the folder of data, which a command run with no
  `--dados` once made (#952). The key of the root goes only with `--com-chave`.

## Who may do what

| Role | May |
|---|---|
| `Administradores` | everything: jobs, configuration, plugins, credentials, people |
| `Executores` | read, and ask for builds, cancel and repeat them |
| `Leitores` | read jobs, builds, logs, tests, artifacts and metrics |
| `Agentes` | only the routes of agents; given to the keys of agents, never to people |

- **The first administrator** comes from the panel (#1173). A server with nobody in it writes a code to its log, and
  to `primeiro-acesso` in the folder of data, which only its user reads; `rpw servico instalar` and `rpw servico
  estado` say it too, with the address of the panel. The panel opens in "Primeiro acesso" and asks for the code, a
  name and a password. The code is asked for from this machine too, as behind a proxy everyone comes from it; it
  changes after five wrong ones, and goes away with the first administrator.
- For a script, the first person made is an administrator, whatever role is asked:
  `echo 'senha' | rpw --dados PASTA usuario criar NOME --senha-definitiva`.
- **Other people** are made by an administrator, in the panel or with `rpw usuario criar NOME --papel Executores`.
  With no password given, the server makes a provisional one, said once. The password somebody else gave is changed
  on the first entry: until then every other route answers 403 `password_change_required`. `--senha-definitiva`
  keeps the one given. `rpw usuario senha NOME` makes a provisional one for who forgot theirs, and signs them out
  of their devices.
- A person signs in with `POST /api/auth/token` and gets a token for a time. With "Manter conectado", the device
  stays signed in for 30 days without use (`servir --manter-dias N`, 0 for nobody), through restarts of the server:
  the panel as an app keeps it in the system's store of secrets, and the browser in a cookie the page cannot read,
  which needs HTTPS or `localhost`. Meus aparelhos, in the menu of the person, lists them and signs any out; an
  administrator sees everyone's. A program (a script,
  `rpw rodar` in another machine) uses a key made with `POST /api/auth/keys`, or on the machine of the server with
  `rpw usuario chave NOME`, kept in `RPW_TOKEN`.
- **A key that leaked, or whose program is gone, ends alone** (#1382). `rpw usuario chaves NOME` lists the keys of a
  person: the start of the id of each, when it was made, last used and ends, and what it is called; never its value.
  `rpw usuario revogar-chave NOME CHAVE` ends one, by its name or by the start of its id, which is also in the key
  itself, after `rvk_`. It is refused from the next request on, and the other keys of that person go on. Both work on the
  folder of data, with the server up or stopped, and with `--servidor URL` and an administrator's key. In the panel:
  Usuários e papéis, "Chaves" on the row of the person. The last use is kept to within five minutes, and keys from
  before 0.1.34 say no date of making. Each key made, rotated or revoked is a line of the audit, with who did it.
- An agent has a key of its own, made by `rpw agentes token NOME --rotulos …`, and nothing
  else.
- Every route under `/api/` asks for a token, except `/health`. Only paths under `/hooks/` are
  reached with no sign-in, and only the plugins that need it put routes there: the webhook of
  GitHub (which checks its signature before reading anything) and `/hooks/metrics` when its
  settings open it.

## Secrets

Credentials are kept in the vault of the core (`ravenrs-secrets`): each one sealed by name, its
fields never written in clear to the disk, never shown by the API or the panel (they list the
name, the kind, what it is for and which jobs and plugins name it), and hidden in every log once
a plugin or a step reads them.

| Kind | Fields | For |
|---|---|---|
| `token` | `token` | a token of GitHub, a PAT of Azure DevOps, a feed |
| `user-password` | `user`, `password` | a login; a step takes each field apart (`nome:user`) |
| `ssh-key` | `private_key`, `passphrase` | a deploy key |
| `arquivo` | `content` | Jenkins's "Secret file": a kubeconfig, an `.npmrc`, a certificate |

Only administrators keep them, from any of three places, and each change goes to the audit
(`pessoa:<nome>`) with who made it:

- **The panel**: the page Credenciais, with the form that makes one, rotates one (the same name
  again) or revokes one.
- **The API**: `POST /api/ci/credentials` with `{"name", "kind", "description", "fields"}` (the
  same name again rotates its value), `DELETE /api/ci/credentials?name=` and
  `GET /api/ci/credentials`.
- **The command line**, here or on another machine: the fields come on the standard input, never
  in the words of the command.

  ```bash
  echo '{"token": "…"}' | rpw credencial criar npm-appogi --tipo token --descricao "feed npm" --servidor http://ci:8090
  rpw credencial listar --servidor http://ci:8090
  rpw credencial apagar npm-appogi --servidor http://ci:8090
  ```

  With `--servidor` (or `RPW_SERVIDOR`) they use the API with the key in `RPW_TOKEN`;
  without, they open the folder of data of this machine, as before.

A pipeline uses one by name: a plugin through its settings (`"credential": "github"`), and a
command through `credentials` ([the pipeline](pipeline.md#credentials-in-a-step)).

The key that opens the vault is, in this order:

1. the variable `RPW_CHAVE` (64 hexadecimal digits), when it is set;
2. the file `cofre.chave` in the folder of data, made the first time with a random key, readable
   only by its owner. A key file that others may read is refused on Linux and macOS.

Keep the key apart from a copy of the data: whoever has both has every secret. On another machine,
the vault opens only with the same key.

## From the terminal, on a server that runs

With `--servidor URL` (or `RPW_SERVIDOR`) and an administrator's key in `RPW_TOKEN`,
what is administered goes to the server running, through its API, and nothing opens a folder of
data on this machine (#929):

| Command | What it does there |
|---|---|
| `rpw agentes listar` | the agents, with the state of each connection the server knows |
| `rpw agentes token NOME [--rotulos a,b] [--executores N]` | a token used once for a new agent |
| `rpw agentes remover NOME` | the agent's key stops working |
| `rpw agentes modelos`, `modelo NOME --lancador ID …`, `modelo-apagar NOME` | the templates that bring agents up |
| `rpw machines [--json]` | the machines of the fleet: idle or not and why, load, memory and what runs on each; a key of any role |
| `rpw machines check` | tries each machine of the templates, from the server: SSH, version of `rpw-agent`, the way back. Ends with 1 when one would not take a build |
| `rpw plugins listar`, `ligar NOME`, `desligar NOME` | switched at once, with no restart |
| `[echo SENHA \|] rpw usuario criar NOME [--papel P] [--senha-definitiva]` | a person, the password from the input, or a provisional one the server says once |
| `rpw usuario senha NOME` | a provisional password, for who forgot theirs |
| `rpw usuario chaves NOME` | the keys of programs of a person, without their values |
| `rpw usuario revogar-chave NOME CHAVE` | one of them, by its name or the start of its id, stops working at once |
| `rpw credencial criar\|listar\|apagar` | the vault ([Secrets](#secrets)) |

Without a server named, `agentes` reads the folder of data, and says that only the server running
knows whether an agent is connected.

## Configuration as code

The jobs, folders, plugins and their settings of a server can live in a `rpw.toml` kept in a
repository, applied with `rpw aplicar` or `servir --config` (see the [README](../README.md)).
The settings of a plugin go under its name:

```toml
url = "https://ci.empresa.dev"

[plugins.email]
settings = { host = "smtp.empresa.dev", port = 587, from = "CI <ci@empresa.dev>", credential = "smtp" }

[plugins.metrics]
settings = { open = true }

[plugins.workspace-cleanup]
settings = { min_free_gb = 10 }
```

`url` is the address people reach the server at. With it, a notice (e-mail, `webhook-out`) and
the status of a commit on GitHub or Azure DevOps link to the page of the build on the panel:
`https://ci.empresa.dev/painel/#/build/apps%2Fsite/42`. The panel opens on that page, after
signing in when no one is; a build the retention took lands on the jobs, saying how many builds the
job keeps. On the desktop, `rpw-painel --abrir build/apps%2Fsite/42` or the whole address
pasted as an argument does the same (#969). Without `url`, there is no link.

The machines that run the builds live there too, as `[[agent_templates]]` (how agents are brought up)
and `[[remote_servers]]` (the other servers this one reads): [A fleet through
Tailscale](agents.md#a-fleet-through-tailscale). With `--remover`, a template the file no longer has
is removed, and only when the file says at least one: a server whose templates were all made by
command keeps them. `rpw validar rpw.toml` checks the templates as well as the jobs.

A pipeline with an error refuses the whole file, and nothing changes. A server started with
`--config` comes up all the same, with the jobs it had, so that an update that reads more strictly
does not stop the builds: the errors are in its log, after `config:`.

## Agents in containers

`agent = { docker = {} }` needs the image of the agent (`pacote/docker/gerar-imagem-agente.sh`, on
the machine of the engine) and the user `rpw` able to reach the engine: the group `docker`,
which is worth root on the machine, or Podman with no root. See
[In a container](agents.md#in-a-container-docker).

## Explaining failures with local AI

The subpackage `rpw-explicador` brings the program and `rpw-explicador.socket`, which
starts one instance per request with `MemoryMax=6G` and no network, out of the server's cgroup.
Download a model once (`sudo -u rpw rpw-explicador baixar --pasta
/var/lib/rpw-explicador/modelos`) and switch the plugin `explain` on. See
[Explaining a failure with local AI](ai.md#explaining-a-failure-with-local-ai).

## What runs on the machine

The service of the RPM runs as `rpw`, with a private `/tmp` and `CPUWeight=50`/`IOWeight=50`
instead of a `Nice`, so the builds see the machine's priority. Agents of another user need the
drop-in `/usr/share/rpw/agentes-de-outro-usuario.conf` (`NoNewPrivileges=false`,
`PrivateTmp=false`). Nothing a build starts outlives it: see
[What a build leaves behind](agents.md#what-a-build-leaves-behind), with what runs in which user,
`/tmp` and priority, and what stays after a restart.

## Watching it

- **Health**: `GET /health` answers `{"status":"ok"}` with no sign-in. The container's healthcheck
  and a service manager can use it.
- **Metrics**: the plugin `metrics` gives the queue, the builds by result, the last build of each
  job, the agents, the plugins and the memory, in the Prometheus format, at `/api/ci/metrics`, or
  at `/hooks/metrics` with `open = true` for a Prometheus with no token.
  `rpw_builds` counts the builds still kept, so it goes down when the retention lets some
  go; for how many builds ran in a day use the counters, which never go down, not even after a
  restart: `increase(rpw_builds_total{status="failed"}[1d])`, or the mean time of a job's
  builds with `rate(rpw_build_seconds_total[1h]) / rate(rpw_builds_total[1h])`. They
  count from `rpw_totals_since_seconds`, the first start of a server with them (#970).
  `rpw_build_leftover_processes_total{job,action}` counts the processes the builds of a job left running at
  their end, `stopped` or `kept`, and `rpw_build_leftover_bytes_total{job}` the memory they held: a job
  that grows there starts a daemon it does not need (#964). What a build measures is
  kept with it, not here ([the pipeline](pipeline.md#what-a-step-measures)).
- **Notices**: the plugins `email` and `webhook-out` tell of a build that failed, of one that passed
  again, or of every build, by what each job says in `notify`.
- **The panel**: Jobs says what waits and why, Fila e agentes shows the last two hours of each
  executor and agent, a build that waits for a plugin switched off offers "Ligar o plugin", and
  Histórico lists every build (`GET /api/ci/history`).
- **Logs**: the server writes to its output (an agent that would not come up, a plugin that did
  not start, a notice that failed, each line of the agents it brought up); with the RPM,
  `journalctl -u rpw`; in the container, `docker logs rpw-teste`. The log of each build is in the panel and at
  `/api/ci/log`.
- **Memory**: about 14 MiB idle, 36 MiB with an agent and a build (see "Feito com RavenRS" in the
  README); `tools/raven-pennyworth/scripts/medir-memoria.sh` measures it again on any machine.

## How much runs at once

With nothing said, a server runs as many builds as its `--executores`, whatever they weigh. With `--capacidade`, it
runs the ones that fit on the machine (#1162):

```bash
rpw servir --capacidade cpu=8,memoria=12G --pressao-maxima 85% --espera-maxima 10m
```

| Option | Unless said | What it does |
|---|---|---|
| `--capacidade cpu=N,memoria=TAMANHO` or `auto` | off | how much of the machine the builds take together. What is left out is all the cores and 75% of the memory. Each build takes what its pipeline says ([`resources`](pipeline.md#weight-and-resources-how-much-of-the-machine-it-takes)), one core when it says nothing |
| `--pressao-maxima 85%` | off | nothing new starts with more than this of the memory in use, whoever uses it. `memoria=85%,carga=1.5,espera=20%` also looks at the load for each CPU and, on Linux, at how long the programs wait for memory (PSI) |
| `--espera-maxima 10m` | `10m` | how long a build that does not fit lets smaller ones go first. Past it, nothing goes in before it |

- The first of the queue that fits goes in. A build larger than the whole capacity runs alone, when nothing else does.
- **A build of higher priority goes in over the cores** (#1438), and over `carga=` of `--pressao-maxima`, when every
  build that runs gives the CPU (`yield = "yes"`): they run with a smaller share while it does. Memory is not given,
  and a build that is `yield = "exclusive"` shares the machine with nobody
  ([Priority while builds run](agents.md#priority-while-builds-run)).
- **A build that waits says why**: `não cabe: pede 8 núcleos, sobram 2`, or `máquina ocupada (memória 82%)`, on the
  queue of the panel, in `rpw status`, `rpw resumo` and the tools of the MCP. The queue of the panel shows how much of
  each machine is in use.
- **The control groups** (Linux). When the server or the agent runs in a slice with a limit of memory of its own,
  such as `user-1000.slice`, a build that says its memory waits for the slice to have it, even with memory left on
  the machine. A step the kernel slows down for that limit says so on its line of activity: *freado pela memória*.
- **Changing it with the server up**: `capacity = { size = "cpu=8,memoria=12G", max_pressure = "85%",
  max_wait = "10m" }` in the file of `rpw aplicar`, or `POST /api/ci/capacity` with the same fields. Only an
  administrator may. What was chosen this way is kept, and wins over the options of the service.
- `rpw servico instalar` takes the three options too. The forecast of the redistribution does not count the capacity.
- Windows gives the cores and the memory, and neither the wait for memory nor the groups.

## Updating

### By itself, through its queue

A server put there by the installer looks for a new version when it starts and every six hours, and updates
itself when an administrator asks (#1168):

```bash
rpw atualizar --servidor http://ci.local:8090 --esperar   # RPW_TOKEN of an administrator
rpw atualizar --ver                                       # only whether there is one, and what it brings
```

1. The build `rpw/atualizar` goes to the queue, behind the others. The server's own process runs it, never an
   agent, also with `--executores 0`.
2. It runs the installer, whose stages are the log of the build. The version running is left alone until the new
   one opens. When it fails, the build fails, the server stays up as it was, and `rpw atualizar --ver` (and
   `GET /api/ci/update`) shows the end of the installer's log. Cancelling the build stops the installer.
3. With the new version in place, the server drains: no build starts, and what waits says *drenando: atualizando o
   servidor*. When nothing runs any more it restarts. The builds that run have an hour for that
   (`servir --prazo-atualizacao 2h`); past it the queue goes on, and the server restarts at the first moment when
   nothing runs. **No build is killed for an update**, and `rpw drenar --cancelar` sends the queue on before.

**On the panel**, an administrator sees the new version on the status bar, with its news and the button that puts
the update in the queue. "Fila e agentes" shows a card with each part of it. When the builds that run take longer
than the hour, the card says which ones, and offers to wait more or to restart now. Restarting now is the only
thing here that stops a build, and the window says which. While the server restarts, the panel keeps its screen, asks
whether it is back and comes back by itself. With the RPM, the window gives the command of the `dnf` to copy.

The restart is the server ending with the code 75, and its service (`rpw servico instalar`) starting it again. The
file of the service is not touched, so `--painel`, `--config` and the rest stay. A server started by hand, or by the
Task Scheduler of Windows, does not restart itself: it says that the new version waits for it.

| The server was put there by | What it does |
|---|---|
| the installer | all of the above |
| the RPM | says there is a version, and to use the `dnf` |
| `cargo run` or a build of your own | says there is a version; it is updated as it was made |

`servir --sem-atualizacao` looks for nothing. `RPW_NEWS_URL` and `RPW_INSTALLER_URL` point to a mirror of
`novidades.json` and `install.cmd` in your network. A job `rpw/atualizar` you had made by hand to do this is no longer
needed: the server takes the name at the first update and keeps yours as `rpw/atualizar-de-antes`, with no triggers.

The agents are updated apart. `rpw machines` shows the ones older than the server: they work, and are brought to its
version by installing it there again.

### By hand, or with the RPM

Drain first (#1153): `rpw drenar` stops handing out builds, to the server's executors and to its
agents, and waits for the ones running to end, saying what is left (`drenando: 1 build(s) rodando
(termostato/varredura #9, há 2m10s), 4 na fila`). The queue keeps taking requests.

- `rpw drenar --servidor URL` with `RPW_TOKEN` of an administrator (403, exit 4, otherwise);
  `rpw --dados PASTA drenar --local` on the machine, as the owner of the data or root, with no
  token: it writes the mark `<dados>/drenando`, and follows the report the server writes beside it
  (`drenando.json`) every second.
- `--prazo 30m` (30 minutes unless said): past it the command ends with an error naming the builds
  still running. They go on, and the server stays draining.
- `rpw drenar --cancelar` sends the queue on again. A server that starts drops a mark left
  behind: a drain belongs to the server that was asked.
- `rpw resumo` says `drenando` while it drains; `GET /api/ci/drain` gives the same in JSON.

Then:

- **RPM**: `sudo dnf install <url of the new release>`. On an upgrade, the `%pre` drains the
  running server (`rpw drenar --local --prazo ${RPW_PRAZO_DRENAR:-30m}`) before the package
  changes, and fails the upgrade if the time runs out, saying why: the build that was running ends
  as passed, not interrupted. `RPW_ATUALIZAR_SEM_DRENAR=1 sudo -E dnf install …` skips it in an
  emergency. An installed version before 0.1.12 does not know `drenar` and is not waited for. The
  service then starts again with the new binary, and the data stays.
- **Service of the installer**: the installer with `RCI_SERVICO=1` replaces the binary and starts
  the service again.
- **Container**: build the image again with the new RPM and `docker compose up -d --build`; the
  volume keeps the data.

An agent started by hand (a service of a user, as `rpw-agente-oficina`) keeps the old
binary loaded after the package is replaced: restart it too (`systemctl --user restart
rpw-agente-oficina`), or what runs on it (fetching artifacts, the steps) stays as it was.

### What happens to the builds when the server restarts

- **Told to stop** (`systemctl stop`, `launchctl kickstart -k`, Ctrl+C): no build starts from that
  moment. The ones running get `--prazo-parada` (15 s unless said) to end. Past it, they are
  interrupted: their steps are stopped with everything they started, and the build ends as
  `interrompido`. Only then the server goes. The unit says `KillMode=mixed` and
  `TimeoutStopSec=30`, so systemd sends the TERM to the server alone and kills what is left only
  after the 30 s. launchd kills a job 20 s after its TERM unless its plist says another `ExitTimeOut`: the 15 s fit under it.
- **Killed with no chance** (`SIGKILL`, the OOM killer, a crash): a step runs in a process group of
  its own, so it outlives the server. Each step keeps a note of its group beside the build's
  folder (`<pasta>.grupos/<passo>`: the group, when its leader started, the server's pid). The next
  server (or agent) that takes the build up stops what is left before running it again, and the
  build's log says `encerrei o que sobrou do passo X do servidor anterior (pid N) (grupo G: …)`. On
  Linux the server already stops it as it starts, by the cgroup of the old build, and the build's
  log says `o passo X do servidor anterior (pid N) não roda mais`. A group whose id is now of another program (its leader started at another time) is left alone. The
  build is taken up again when its lease ends (60 s).
- **On Windows** the notes are not written (no process groups there): a server killed in the middle
  of a step leaves the step running until it ends by itself.

The database moves to a new version by itself when the server opens it. Going back to an older
version after that is not guaranteed: `rpw backup criar` before updating.

## When something goes wrong

| What you see | What it means | What to do |
|---|---|---|
| a build refused with `falta o plugin X` | the pipeline names a step, a scm or a publisher of a plugin switched off or missing | `rpw plugins listar`; switch it on (`plugins ligar X`), or install the external one in `plugins/` |
| a plugin `recusado: …` in `plugins listar` | it does not fit: a version it does not accept, a dependency missing or switched off | the reason is in the state; `rpw plugins info X` shows its dependencies and permissions |
| a build waits in the queue for ever | it asks for `agent = { label = … }` and no agent with that label is connected, nor a template that brings one | `rpw agentes listar` lists the agents and their labels; start one, or add a template ([Build agents](agents.md)) |
| a short build waits for a long one to end | the two have the same priority, the long one says `yield = "no"` or `"exclusive"`, the machine has no free executor, or the agent is older than the server | ask for it with `--prioridade` (or `priority` in its `cron` trigger), give the machine more than one executor, and update the agent ([Priority while builds run](agents.md#priority-while-builds-run)) |
| a build waits with `pouca memória livre para rodar ao lado de quem cede a CPU: há …, e são precisos …` | a build gives the CPU on that machine, or this one would go in over its cores or its load, and the memory measured there does not cover what the build takes and a tenth of the machine's | nothing: it goes in when the memory is free. Say what the build takes in [`resources`](pipeline.md#weight-and-resources-how-much-of-the-machine-it-takes) so the number is true |
| a build waits with `esperando máquina ociosa: …` | every machine that may take it is over the load or under the memory of its rule, or has no free executor | wait: it leaves by itself when one is idle. `rpw machines` says what each is doing. To change the rule, `--max-load` and `--min-free-memory` ([Where a build goes](agents.md#where-a-build-goes)) |
| `o tailscale … não está no PATH deste servidor` | a template takes its machines from the tailnet, and the server does not find the program | install it, or say where it is with `program` beside `tag` |
| a build refused for room on the disk | `workspace-cleanup` found less free space than `min_free_gb` | free the disk, or lower `min_free_gb` |
| `o job X não aceita pedidos pela API` | the job has no `{"id": "api"}` in its `triggers` | add it to the job |
| the GitHub webhook answers 401 | the signature does not match the secret of any job watching it | the secret of the webhook at GitHub and the credential the job names must be the same text |
| a notice that never arrives | `notify` names a notifier switched off, or its settings are wrong | the line `aviso <id>: …` in the log of the build says which |
| `nem docker nem podman no PATH` | a step of the plugin `docker` on a machine without an engine | install one, or say the engine in the plugin's settings |
| `falta o cargo neste agente` | a step `cargo` where `cargo` is not in the `PATH` | install Rust for the user that runs the agent, or say `program` in the settings of `cargo` |
| the server does not start: the address is in use | another program listens there | `--endereco` with another port, or stop the other one |
| the vault does not open | the key is not the one the vault was sealed with, or its file can be read by others | the variable `RPW_CHAVE` or the file `cofre.chave` of the machine that made it, mode `600` |

For a bug report: `rpw --versao`, the output of `rpw plugins listar --format json`, the
log of the build and of the server around the time, and what the pipeline says.
