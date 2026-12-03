---
name: ravenrs-github
description: Fluxo de trabalho do RavenRS no GitHub - toda mudança nasce numa issue, vai num branch com pull request que a fecha, passa pelo cargo xtask pr local e termina nas novidades citando as issues. Use sempre que for começar uma tarefa, corrigir um bug, revisar ou avaliar o PR de alguém, abrir, juntar ou descrever um PR, registrar o que ficou de fora, preparar novidades ou publicar uma versão, mesmo que o pedido não cite GitHub, issue ou PR.
---

# Fluxo do GitHub no RavenRS

Adotado em 2026-11-06, depois do primeiro PR de contribuidor (#1). Vale para todo mundo: quem mantém, quem contribui e os agentes.

O ciclo é este: **issue → branch → PR que fecha a issue → revisão → merge → novidades citando a issue**.

## 1. Comece pela issue

Antes de escrever código, abra a issue em https://github.com/alexkads/RavenRS/issues, ou use a que já existe:

```bash
gh issue create --title "<o que muda>" --body-file issue.md
```

O corpo diz **o que** e **por quê**, e lista o que fazer como caixas de marcar (`- [ ]`). Pedido grande vira várias issues pequenas, uma por entrega.

## 2. Branch e PR

- Um branch por issue, a partir do `master` atualizado. Os agentes usam o prefixo `claude/`.
- Commits no padrão da casa: `<tempo> - <tipo>(<escopo>): <descrição>`, em pt-BR.
- A descrição do PR segue `.github/PULL_REQUEST_TEMPLATE.md`: o que muda e por quê, como foi testado e as limitações. Ela cita `Closes #N` para o GitHub fechar a issue no merge.
- Componente criado ou alterado (widget, motor com tela, tipo de `ravenrs-app*`) entra no `tools/raven-feature-center` com todos os recursos no mesmo PR, e o PR cita a saída do `scripts/feature-center-coverage.py`. A regra está na skill `ravenrs-feature-center`.
- A mudança é contada em `changelog.d/<issue>.md`, um arquivo por PR, em inglês (formato em `changelog.d/README.md`). Ninguém edita `## [Unreleased]` do `CHANGELOG.md`: o `cargo xtask pr` recusa. Um PR aberto que já editou move a sua linha para lá no próximo `chore(merge)`.
- Explique o motivo de cada dependência nova ou atualizada (falha de segurança, plataforma, licença). Quem revisa precisa entender sem perguntar.

```bash
gh pr create --base master --head <branch> --title "<título>" --body-file pr.md
```

## 3. Validação sem CI hospedado

Não há GitHub Actions: a conta não pode usá-lo. A validação é local, e o resultado vai escrito em "How it was tested":

```bash
cargo xtask pr
```

Esse é o gate do PR, e roda na máquina de quem desenvolve: nada de macpro nem Raven Pennyworth (decisão do Alex, 28/11/2026). Enquanto se trabalha, `cargo xtask lint` itera sem testes e `cargo xtask dev` confere, com testes, só os pacotes alterados, em minutos. O `lint` nunca substitui o `dev` antes do commit nem o `pr` antes do merge. O `pr` roda rustfmt; clippy em todo pacote que a mudança atinge, em qualquer profundidade; e testes dos pacotes alterados e dos dependentes diretos (`scripts/changed-packages.py`, contra `origin/master`). Um dependente direto que não foi alterado e puxa a IA local ou o codificador de vídeo sem que a mudança chegue neles passa só pelo clippy, e os testes dele ficam para o `cargo xtask release`. `Cargo.toml` e `Cargo.lock` são lidos entrada por entrada, então crate novo ou bump de versão não viram o workspace inteiro. Os testes rodam no `cargo-nextest`, obrigatório (`cargo install cargo-nextest --locked`). O que compila roda na worktree da tarefa ou do lote, com o target dela, que sai depois da última compilação (skill `ravenrs-check`, seção "Uma worktree por tarefa ou lote"). Quem implementa roda o `cargo xtask dev`. Quem revisa só lê o diff, sem compilar. O `cargo xtask pr` roda uma vez por lote, no fim, e não uma vez por PR. Ao final ele imprime o tempo de cada etapa, e o PR registra o total, as três etapas mais lentas e se o diretório de build começou vazio. Uma worktree nova não precisa recompilar o que outra já compilou: o script usa por padrão o cache próprio (`crates/ravenrs-xcache`), e `RAVENRS_XCACHE=0` troca pelo Kache, quando instalado. Como rodar, ler e manter o gate está na skill `ravenrs-check`. O completo, com wasm32, features opcionais, MSRV, `cargo deny`, documentação e builds web, é `cargo xtask release`. Ele roda antes de publicar uma versão, ou quando o Alex pedir. Os benchmarks e o gate de desempenho só rodam quando ele pedir, com `RAVENRS_GATE=1` (skill `ravenrs-desempenho`). Linux e Windows ficam nas limitações, a menos que tenham sido rodados.

## 4. Revisão e merge

- Revise o PR de quem contribui: rode a branch, os testes e o fluxo de ponta a ponta antes de aprovar, numa worktree própria. Aponte cada problema com arquivo e linha. O PR de um agente desta casa, que já rodou o `dev`, é revisado só pela leitura do diff, e o gate fica para o fim do lote.
- O merge só acontece depois da revisão, e por quem mantém o projeto. Quem é autor do PR não consegue aprovar o próprio PR no GitHub.
- Ajustes de revisão em PR já juntado vão num PR novo, que cita o anterior.

## 5. O que ficou de fora vira issue

Cada limitação que sobra (sem teste em outro sistema, serviço real não testado, passo manual) vira uma issue nova, linkada no PR. Nada fica só no texto.

## 6. Novidades citam as issues

No Raven Finanças, cada versão em `examples/family-finance/novidades.json` e no topo de `historico-de-novidades.json` tem:

- `contribuidores`: nomes de quem fez a versão, como aparecem em `git log --format=%an <versão anterior>..`;
- `issues`: os números das issues que a versão fecha. O diálogo de novidades mostra cada uma como link, em "Issues resolvidas".

O teste `the_three_release_files_agree` exige os dois campos. O campo `issues` vale a partir da 0.1.32.

Para listar as issues fechadas desde a versão anterior:

```bash
gh issue list --state closed --search "closed:>=<data da versão anterior>" --json number,title
```

## 7. Versão

A publicação segue `docs/VERSIONING.md`. No PR de versão, o `cargo xtask changelog` junta as notas de `changelog.d/` no `CHANGELOG.md` antes de a seção ganhar o número. O commit da versão do app é o último, num PR de versão próprio, e a tag anotada `vYY.R.P` fica nesse commit. A publicação vai camada por camada, na ordem do `camadas.toml` (#1087): `python3 scripts/camadas.py publicacao` lista um `cargo publish --workspace` por workspace, do núcleo à infra da raiz, e quem mantém o projeto os roda nessa ordem.
