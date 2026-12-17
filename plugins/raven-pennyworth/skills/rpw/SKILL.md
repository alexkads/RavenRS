---
name: rpw
description: Runs builds on Raven Pennyworth and finds out why they failed without reading whole logs, writes and checks `.rpw.toml` pipelines, and takes the evidence of a build to a pull request. Use whenever the user mentions Raven Pennyworth, `rpw`, a `.rpw.toml`, a build or a job of their CI server, or asks to run the tests "no CI", "no Raven Pennyworth" or "na macpro", or to attach the evidence of a build.
---

# Raven Pennyworth for coding agents

Raven Pennyworth is a CI/CD server: jobs, builds and their logs, agents, a vault of credentials. This
skill keeps a session cheap: it reads the **summary** of a build (a few hundred tokens), never the
whole log (thousands), unless the summary is not enough.

## The tools

With the MCP server `rpw` connected (the plugin `raven-pennyworth` brings it; `rpw ia instalar`
keeps the key), use its tools. Without it, the
command line does the same, with `--format json`.

| To | MCP tool | Command line |
|---|---|---|
| see every job and the queue, of every server | `resumo_geral` (the other servers in `outros_servidores`) | `rpw resumo` |
| read a build of another server | `build`, `log`, `historico` with `servidor` | the panel of that server |
| know what broke since the last message | the hook of the plugin tells it; `rpw avisos` | `rpw avisos --format json` |
| run a job and wait for it | `rodar` with `esperar: true` | `rpw rodar JOB --esperar > /dev/null; rpw resumo JOB --format json` |
| know why a build failed | `build` | `rpw resumo JOB [NUMERO] --format json` |
| read one step only | `log` with `passo` (the `failed.step` of the summary) | `rpw log JOB NUMERO` |
| check a pipeline before applying it | `validar_pipeline`, `esquema_pipeline` | `rpw validar .rpw.toml --format json`, `rpw esquema` |
| convert a Jenkinsfile | `converter_jenkinsfile` | `rpw converter Jenkinsfile` |
| see whether an `azure-pipelines.yml` runs, before the push | `converter_azure_pipelines` | `rpw azure conferir azure-pipelines.yml --branch NOME` |
| take the evidence to a pull request | `evidencia` | `rpw evidencia JOB NUMERO PASTA` |
| cancel, run again | `cancelar`, `repetir` | the panel |

## How to work

1. **Run and wait in one call**: `rodar` with `esperar: true` answers the summary when the build
   ends. On the command line, run `rodar --esperar` in the background, send its output to
   `/dev/null`, and read the summary when it ends.
2. **Read the summary first.** It says the stage and the step that failed with their last 30
   lines (progress and tests that passed are left out), the tests that failed with their
   message, the diagnostics of `cargo` with file and line, and what the build kept. That is
   almost always enough to fix the cause.
3. **Open the log of one step** only when the summary is not enough: `log` with `passo` and a
   `limite`. Never ask for the whole log of a long build.
4. **Before applying a pipeline**, check it with `validar_pipeline`: each error comes with its
   line. `esquema_pipeline` says every field.
5. **Another server**: a job that is not in `jobs` of `resumo_geral` may be in
   `outros_servidores`. Read it with the same tools and `servidor` (its name there); nothing acts
   on it from here, so to run it, speak to that server. Never read a key over `ssh` for this.
6. **A warning of the hook** ("Raven Pennyworth: N build(s) quebrado(s)") names the job, the
   number, the server and the last lines: if it has to do with the work, tell the person before
   going on, and read the whole summary with `build`.
7. **Evidence**: `evidencia` downloads the artifacts, `log.txt` and `resumo.md` to a folder; attach
   `resumo.md` and what matters to the pull request.

## The exit codes of the command line

`0` done (the build passed), `1` the build failed, `2` wrong words, `3` no server, `4` no
permission (no key, or a key of a reader for an action), `5` the server refused (a job that is not
there), `6` an error on this machine. With `--format json` an error is
`{"codigo", "saida", "mensagem"}`.

## Access

The server is `RPW_SERVIDOR`; the key is `RPW_TOKEN`, or the one saved by
`echo CHAVE | rpw ia instalar --chave -` (readable only by its owner). A key of the role
Leitores reads everything and runs nothing: the tools that act are not listed. Never print a key,
and never put one in a file of the repository.

## Do not

- Do not read whole logs to find an error: read the summary.
- Do not wait in a loop of `status`: use `rodar` with `esperar`.
- Do not apply a pipeline without `validar_pipeline`.
- Do not look for secrets in a log: the server hides them as `****`.

More: `tools/raven-pennyworth/docs/ai.md` in the repository.
