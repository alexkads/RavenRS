# Running and moving from Azure Pipelines

Who keeps a pipeline in Azure finds out that it is broken by pushing and waiting for a queue. The
plugin `format-azure-pipelines` runs the same `azure-pipelines.yml` in Raven Pennyworth, **as it is
and without publishing**: the stages and jobs in the order of the file, the conditions decided for
the branch, the templates and the variables expanded, and the scripts for real. What would send
something out is told of in the log.

It serves two uses:

- **a simulation**: the file goes on being Azure's, and a build here says before the push whether it
  works;
- **a move**: `rpw azure converter` writes the `.rpw.toml` of the same file, with a note for each part
  that is different.

The file never chooses to publish. Only an administrator does, in the settings of the job.

## Checking a file, with no server

```bash
rpw azure conferir azure-pipelines.yml                     # what would not run, with its line
rpw azure conferir azure-pipelines.yml --branch release/2  # with the conditions of another branch
rpw azure conferir azure-pipelines.yml --ajustes azure.toml
```

The last line says `roda inteiro`, or how many parts have no counterpart. `--ajustes` is a TOML file
with what the job will say under `azure` ([The settings](#the-settings-of-the-job)). Without
`--branch`, the branch is `main`.

Every part of the file ends in one of four ways:

| Mark | Means | Example |
|---|---|---|
| (converted) | the same thing here | `stage`, `job`, `script`, `condition`, `matrix`, `template` |
| `aviso` | converted, with a difference worth knowing | the `timeoutInMinutes` of one job among many becomes the limit of each of its steps |
| `ignorado` | left out because it does not run in this build, or because the server does it alone | a stage whose condition does not hold for the branch, `checkout: self`, `trigger` |
| `não convertido` | no counterpart: the pipeline would not do the same without it | a task of the Marketplace, `resources`, `extends` |

| Code | Means |
|---|---|
| 0 | everything runs |
| 1 | a part was not converted, or the file could not be read |
| 2 | the command was asked wrong |

## Running it as it is

A job with the format `azure-pipelines`, or one that reads the file of its repository:

```toml
[[jobs]]
name = "loja/main"

[jobs.settings]
pipeline_from = "scm"
scm = { id = "git", url = "https://git.exemplo/loja.git", credential = "git-loja", file = "azure-pipelines.yml" }

[jobs.settings.azure]
grupos.loja = { TOKEN = "loja-token", AMBIENTE = { valor = "teste" } }
registros.casa = { endereco = "registro.exemplo", credencial = "registro" }
```

The file is read again at every build, with the branch and the parameters of that build. A file with
one part not converted **refuses the build with every error on its line**, and nothing runs: a
pipeline never runs with a part missing. Templates are read from the same commit as the file, never
from outside the repository.

The plugin needs `format-toml`, which makes the flow, and `shell`. A file that uses an image needs
`docker`; one that publishes artifacts or test results, `artifacts` or `junit`. The error names the
plugin that is missing.

### The settings of the job

What Azure keeps outside the file goes under `azure` in the settings of the job:

| Key | Example | What it does |
|---|---|---|
| `publicar` | `true` | the build publishes, as in Azure. Without it, or with `false`, nothing goes out |
| `grupos` | `grupos.loja = { TOKEN = "loja-token", AMBIENTE = { valor = "teste" } }` | each variable group by its name. A text is a credential of the vault (`nome` or `nome:campo`); `{ valor = … }` is the value itself. A group the file uses and nobody described is an error |
| `variaveis` | `variaveis = { "System.TeamProject" = { valor = "loja" } }` | the variables set in the page of the pipeline, and those only Azure gives |
| `registros` | `registros.casa = { endereco = "registro.exemplo", credencial = "registro" }` | each service connection of Docker, with the address and a credential of the kind `registry` |
| `imagens` | `imagens = { "ubuntu-*" = "any" }` | the label of the agent for each `vmImage` or pool; `any` is whatever agent |

Without `imagens`, `ubuntu-*` asks for an agent with the label `linux`, `macos-*` for `macos`,
`windows-*` for `windows`, and a file with no `pool` for `linux`. An agent has the labels it was given
and no other, so a server on one machine usually says `"ubuntu-*" = "any"`. The setting `imagens` of
the plugin says the same for every job, as a text: `ubuntu-*=any, macos-*=macos`.

### What publishing is

Without `publicar`, each of these becomes a step that only writes what would go out, beginning with
`pulado por ser publicação`:

- the `push` of `Docker@2`. The image is still built, so a broken `Dockerfile` is found. What would
  send it in the `arguments` of a `build` (`--push`, `--output type=registry`, `--cache-to
  type=registry`) is taken out and told of, and an option the converter does not know is an error;
- a `DotNetCoreCLI@2` that sends something out: `nuget push`, `ef database update`, a
  `PublishProfile`;
- a `deployment` job, whole;
- the tasks that deploy or send: `AzureWebApp`, `AzureCLI`, `KubernetesManifest`, `HelmDeploy`,
  `CopyFilesOverSSH` and the like.

With `publicar = true`, the image is sent and a `deployment` runs the steps of
`strategy.runOnce.deploy`, with no approval: the build does not stop to wait for someone. The tasks
that deploy go on being only told of.

**A script is a script.** `script: kubectl apply …` runs, in a simulation too. The converter warns when
it knows the program, and the way to keep it out is a `condition`, or not giving the job the
credential.

## What maps to what

| Azure Pipelines | Raven Pennyworth |
|---|---|
| `stages`, `jobs`, `steps` | one stage per job, named `Stage / Job`, in the order of `dependsOn` (`needs`). Jobs that could run together run one after the other |
| `strategy: matrix` | a stage for each leg, with its variables |
| `condition` | what depends on the branch, the reason or a fixed variable is decided when the file is read. `succeeded()`, `failed()`, `always()` and `succeededOrFailed()` become `when.result` |
| `template` (stages, jobs, steps, variables), `parameters`, `${{ if }}`, `${{ elseif }}`, `${{ else }}`, `${{ each }}` | expanded before anything else; an error keeps the line and the file it came from |
| `parameters` of the pipeline | parameters of the build: `bool`, `choice` or `text` |
| `variables`, `$(NOME)`, `$[ … ]` | variables of the build and of the stage. A name with a point is also there as Azure does it: `Build.BuildId` is `BUILD_BUILDID` |
| `##vso[task.setvariable]`, with `issecret` and `isOutput` | the next steps read the variable, and a secret one is hidden in the log |
| `##vso[task.logissue]`, `task.setsecret` | a line of the log, and a value the log hides. Any other that changes the build is not converted |
| `script`, `bash`, `pwsh`, `powershell`, `CmdLine`, `Bash`, `PowerShell` | `sh` with the same `shell`, `dir`, `env`, `timeout`, `retry` and, for `continueOnError`, `unstable` |
| `container` of a job | `container` of the stage |
| `Docker@2` | `docker/docker-build` and `docker/docker-push` |
| `DotNetCoreCLI@2` | the `dotnet` command it would run |
| `UseDotNet@2`, `UseNode@1`, `NodeTool@0` | a step that checks the version the agent has |
| `PublishTestResults` with JUnit | `junit` |
| `publish`, `download`, `PublishPipelineArtifact`, `PublishBuildArtifacts`, `DownloadPipelineArtifact`, `DownloadBuildArtifacts` | `artifacts`, with the files passed to the next stages by the folder `.azure/guardados` |
| `Cache@2` | nothing: the agent keeps what it has |
| `pool`, `demands` | the label of the agent, by `imagens` |
| variable groups, service connections | `grupos` and `registros` in the settings of the job |
| `trigger`, `pr`, `schedules` | the `triggers` of the job, or a job of many branches ([Moving from Jenkins](migrating-from-jenkins.md#what-maps-to-what) has the table) |
| Azure Repos, the status of the pull request | the plugin `azure-devops` |

## What is different while it runs

- **One agent, one folder.** The whole build runs in one agent and every job shares the folder, the one
  of staging included. A file whose jobs ask for agents with different labels is not converted.
- **A stage is not a clean machine.** What a job leaves in the folder is there for the next one, so a job
  that forgot a `download` can work here and fail in Azure.
- **No limit of 60 minutes** is put on a job that says none.
- **`always()` does not run after a cancel**, only after a failure.
- **The tools are those of the agent**, not those of the hosted image.
- **The `arguments` of a task are split into words when the file is read**, with the variables filled. One
  that only has a value while the build runs goes as a single word, which an `aviso` says.

## How big a file may be

A file is read by the server, so it has limits. Past one, the build is refused with one error that says
which:

| What | Limit |
|---|---|
| one YAML file | 2 MiB |
| files of templates read | 100 |
| stages, jobs and legs of a matrix | 300 |
| parts of the YAML after the templates and the `${{ each }}` | 200 000 |
| text after them | 16 MiB |
| levels, counting the templates in templates | 100 |
| text of one expression | 1 MiB |
| variables inside variables | 32 levels |

## Converting it into a `.rpw.toml`

```bash
rpw azure converter azure-pipelines.yml                       # the TOML on the screen
rpw azure converter azure-pipelines.yml --saida .rpw.toml     # to a file; --substituir to overwrite
```

The notes go as comments at the top, each with its line in the YAML. The TOML is of **one branch and
one set of parameters**: what the conditions leave out is not in it, and a parameter that a
`${{ }}` uses stays with its default, which a note says. Convert with `--branch` for the branch that
matters and write by hand the `when` of the others.

A program does the same with `POST /api/ci/azure-pipelines/convert` and
`{"text", "file"?, "branch"?, "files"?, "settings"?}`, and a session of AI with the tool
`converter_azure_pipelines` ([Raven Pennyworth for sessions of AI](ai.md)).

## What has no counterpart, and what to do

| Azure Pipelines | Why there is none | Instead |
|---|---|---|
| `extends`, `resources` of other repositories | a build reads one repository | copy the template into the repository |
| tasks of the Marketplace, `VSBuild@1`, `VSTest@2`, `NuGetCommand@2`, `InstallSSHKey@0` | each is a program of its own | a `script` with the command the task runs |
| approvals, checks of an environment | a build never stops waiting for someone | a second job, started by a person |
| `$[ dependencies… ]` in a variable, `counter()` | the value is only known while the build runs, or by Azure | pass the value by a file of the folder, or by `setvariable` |
| a matrix made while the build runs | the stages are known before it starts | write the legs |
| `continueOnError` on a job | a stage that fails fails the build | put it on the steps |
| `pool: server` | there is no job without an agent | a `script` |

## Switching without a day with no CI

1. **Check the file** with `rpw azure conferir` until it says `roda inteiro`.
2. **Make the job** without `publicar`, and the credentials it names in the vault. Use ones that only
   read, where there are any.
3. **Run both for a week.** A build here that passes and one there that fails is usually a tool or a file
   the folder already had: see [What is different while it runs](#what-is-different-while-it-runs).
4. **To stay in Azure**, stop here: the job is the simulation, and the file goes on being one.
5. **To move**, ask an administrator for `publicar = true` in one job, and stop the pipeline in Azure in
   the same hour, so nothing is published twice. Convert the file into a `.rpw.toml` when nobody needs
   the YAML any more.
