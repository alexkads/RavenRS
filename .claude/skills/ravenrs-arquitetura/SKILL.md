---
name: ravenrs-arquitetura
description: Mapa da arquitetura do RavenRS, framework de GUI em Rust com wgpu para desktop e WebAssembly. Diz onde cada mudança entra, quais fronteiras entre crates preservar e como verificar. Use sempre que for criar ou alterar componentes, BuildCx, renderer, plataformas, tokens, a linguagem de expressões (ravenrs-criteria), o motor de relatórios (ravenrs-report), o editor de relatórios, impressoras de etiqueta e cupom, ou ao responder como o RavenRS funciona por dentro, mesmo que o pedido não cite "arquitetura".
---

# Arquitetura do RavenRS

Esta skill é um mapa. O detalhe fica nos documentos do repositório, para existir uma só fonte da verdade. Leia o documento indicado antes de mudar a área.

| Documento | Quando ler |
|---|---|
| `ARCHITECTURE.md` | Grafo de crates (§3), módulos (§3.1), pipeline de frame (§4), reatividade (§5), extensão de componentes (§6), status (§11), decisões (§12) |
| `docs/QUALITY.md` | Definição de pronto, checagens e orçamentos de desempenho |
| `CONTRIBUTING.md` | Passo a passo para adicionar um componente e estilo de código |
| `docs/PARITY.md` | O que existe e o que falta em componentes |
| `docs/REPORTING.md`, `docs/REPORTING-PARITY.md` | Desenho, fases e paridade dos relatórios |
| `docs/design-system/README.md` | Regras visuais e tokens |
| `docs/AUTOMACAO-COMERCIAL.md`, skill `ravenrs-fiscal` | NF-e, sandbox, caixa, etiquetas, pagamentos e o que falta para vender |
| Skill `ravenrs-check`, `crates/ravenrs-xcache/README.md` | Gate local, tempos por etapa e o cache de compilação entre worktrees (Kache ou `ravenrs-xcache`) |
| Skill `ravenrs-acoplamento` | Antes de criar ou mover módulo ou crate, ou de acrescentar `use crate::…` entre módulos de topo: camadas, ciclos e a regra `module_cycle` |
| Skill `ravenrs-voz`, `crates/ravenrs-ai/README.md` | Voz local (Kokoro), fonemas pt-BR, qual voz em cada uso, diagnóstico de fala errada e narração gravada |
| Skill `ravenrs-filmes`, `crates/ravenrs-movie/README.md` | Gravar, conferir e embutir os filmes de treinamento |
| Skill `ravenrs-site`, `docs/SITE_SEO.md` | Montar, percorrer com Playwright e publicar o site |

Se o código contradisser um documento, confie no código e corrija o documento na mesma mudança.

## Onde cada mudança entra

| Tarefa | Onde mexer | Também atualizar |
|---|---|---|
| Novo componente | Módulo no crate da família, `crates/ravenrs-widgets-<família>/src/` (`grid`, `lists`, `scheduler`, `dock`, `imaging`, `charts`, `chat`; tabela em §3.1), reexportado no `lib.rs` dele e no do `ravenrs-widgets`; se for runtime, serviço, tipo de valor usado por mais de uma família ou controle básico, em `crates/ravenrs-widgets-base/src/`, e se for de uso geral das famílias (navegação, comandos, editores de formulário, status), em `crates/ravenrs-widgets-kit/src/`; reexportado no `lib.rs` do crate e no do `ravenrs-widgets` | Testes em `crates/ravenrs-widgets/tests/`, página com todos os recursos em `tools/raven-feature-center` e entrada em `recursos.json` (skill `ravenrs-feature-center`, obrigatório), amostra em `examples/component-gallery` (a demonstração em inglês do site), `README.md`, `docs/PARITY.md`, auditoria em `docs/QUALITY.md` |
| Serviço para componentes (entrada, overlay, rolagem) | `context.rs` (`BuildCx`) e `ui.rs` | §6.1 do `ARCHITECTURE.md` |
| Animação | Matemática em `ravenrs-animation`; runtime em `ravenrs-widgets-base/src/motion.rs`; componentes usam `cx.motion` e `theme.motion` | §6.5 do `ARCHITECTURE.md`, `crates/ravenrs-widgets/tests/suite/motion.rs` |
| Acessibilidade | `ui/access.rs` e `ravenrs-core/src/access.rs`; pontes em `access.rs` de cada plataforma | Testes de acessibilidade |
| `DataGrid` | `crates/ravenrs-widgets-grid/src/grid/`; lógica pura em `query.rs` | Tabela de paridade em §6.2, `benches/grid_query.rs` |
| Nova primitiva de desenho | `ravenrs-core/src/scene.rs`, `ravenrs-render/src/renderer.rs`, `crates/ravenrs-render/shaders/` | `crates/ravenrs-render/tests/offscreen.rs` |
| Token ou tema | `docs/design-system/tokens.json` e `ravenrs-style`, sempre juntos | `docs/design-system/README.md` |
| Mais de uma janela do mesmo app | `crates/ravenrs-widgets-base/src/windows.rs` (`Windows`) e `context/child_window.rs` (`ChildWindow`, o que `cx.window` abre); no desktop, `crates/ravenrs-platform-native/src/children.rs` e `pane.rs`. Uma `Ui` por janela, o mesmo estado (decisão 13) | `crates/ravenrs-widgets/tests/suite/windows.rs` e `dock_windows.rs`, sem janela real (o segundo sobre a área de trabalho simulada do `ravenrs-e2e`, `src/desktop.rs`); §6.1 e §10 do `ARCHITECTURE.md` |
| Arraste e encaixe do `DockArea` | `crates/ravenrs-widgets-dock/src/dock/`: alvos em `targets`, gesto em `drag`, janelas em `floating` e `native`, arranjo salvo em `layout` | `crates/ravenrs-widgets/tests/suite/dock.rs` e `dock_windows.rs`; `DockDriver` em `testing.rs` |
| Plataforma | `ravenrs-platform-native` e `ravenrs-platform-web`; confira se a outra precisa do mesmo | §10 do `ARCHITECTURE.md` |
| Função ou operador de expressão | `crates/ravenrs-criteria/src/`; funções no catálogo de `functions.rs` | Ida e volta em `format.rs`, `eval.rs`, `validate.rs`, `sql.rs` conforme o caso |
| Formas vetoriais, layout de gráfico, desenho de códigos de barras | `crates/ravenrs-graphics/src/`: `vector`, `chart`, `barcode` | Testes no próprio crate; ver quem usa em `ravenrs-report` e em `crates/ravenrs-widgets-charts/src/chart.rs` (`Chart`, `Barcode`, feature `charts`) |
| O que um código de barras é, GTIN | `crates/ravenrs-barcode/src/lib.rs`, sem nada de desenho | `ravenrs-graphics` reexporta; `ravenrs-nfe`, `ravenrs-pos` e o editor `Gtin` usam direto |
| Modelo da aplicação, sem GUI | `crates/ravenrs-app/src/`: `entity`, `model/`, `space`, `action`, `controller`, `frame`, `module` | Testes no próprio crate, `tests/suite/layers_properties.rs` e `tests/suite/behavior.rs`; plano em `~/.claude/plans/agora-no-est-gio-que-iridescent-cray.md` |
| Atributos de `#[derive(BusinessObject)]` | Leitura em `crates/ravenrs-app-spec/src/lib.rs`, código gerado em `crates/ravenrs-app-derive/src/lib.rs`, leitura em tempo de execução em `crates/ravenrs-app/src/source.rs` (feature `source`), tipos em `crates/ravenrs-app/src/object.rs`. Atributo novo entra nos três | Erros em `crates/ravenrs-app/tests/ui/` (`TRYBUILD=overwrite` ao mudar, revisando o `.stderr`); `crates/ravenrs-app-spec/tests/entities.rs` compara derive e fonte; `docs/APP-FRAMEWORK.md` |
| Registros guardados sem banco | `Storage` em `crates/ravenrs-core/src/storage.rs`; `MemoryDatabase::stored_in`, `export_json`, `import_json` em `crates/ravenrs-app/src/space.rs`; `StoredModel` em `model/store.rs`; `App::keep_in` em `crates/ravenrs-app-ui/src/app.rs`; IndexedDB em `crates/ravenrs-platform-web/src/storage.rs` | `crates/ravenrs-app/tests/suite/kept.rs`, `crates/ravenrs-app-ui/tests/suite/kept.rs` |
| Registros em SQLite | `crates/ravenrs-app-sqlite/src/lib.rs`, testes em `tests/suite/space.rs`; `ChangeSet` e `run_query` em `crates/ravenrs-app/src/space.rs` são compartilhados entre os `ObjectSpace` | |
| Permissões, entrada e auditoria | `crates/ravenrs-app/src/security/`; telas em `crates/ravenrs-app-ui/src/security.rs` e `model_editor.rs` | `crates/ravenrs-app/tests/suite/security.rs`, `crates/ravenrs-app-ui/tests/suite/security.rs`, revisão com as skills `securitymaxxing:authz` e `authn` |
| Lista como gráfico, agenda ou árvore | `crates/ravenrs-app-ui/src/list_editors.rs` | `crates/ravenrs-app-ui/tests/suite/list_editors.rs`, `examples/quick-plan` |
| Estados e lembretes | `crates/ravenrs-app/src/workflow.rs`; janela em `crates/ravenrs-app-ui/src/reminders.rs` | `crates/ravenrs-app/tests/suite/workflow.rs`, `crates/ravenrs-app-ui/tests/suite/workflow.rs` |
| Ações declaradas (`#[action(set = ...)]`) | `crates/ravenrs-app/src/record_action.rs` (`RecordAction`, `Action::assign`); leitura de `campo = expressão; ...` em `Criteria::assignments` (`crates/ravenrs-criteria/src/parse.rs`); atributo em `ravenrs-app-spec` e `ravenrs-app-derive` | `crates/ravenrs-app/tests/suite/record_actions.rs`, `tests/live.rs` (pelo interpretador), `crates/ravenrs-app-spec/tests/entities.rs` |
| Recurso novo do framework | Uma demonstração em `tools/raven-feature-center/src/model.rs` | `tools/raven-feature-center/tests/suite/tour.rs` |
| Avisos de módulo, trabalho em segundo plano, registro único, números, rascunhos, janela de balcão, bloqueio | `crates/ravenrs-app/src/`: `module`, `records`, `entity`; `crates/ravenrs-app-ui/src/`: `background`, `shell`, `session` | `crates/ravenrs-app-ui/tests/suite/counter.rs`, "Caixa de exemplo" em `tools/raven-feature-center` |
| Andamento de um trabalho longo (barra, job, motor, ferramenta): `Progress<T>` | `crates/ravenrs-progress/src/`: `progress` (o trait), `adapt`, `throttle`, `channel`, `recorder`, `value` | `docs/PROGRESS.md`, `crates/ravenrs-progress/tests/suite/` |
| Teclas de uso o dia todo, leitor de código | `crates/ravenrs-widgets-kit/src/counter.rs` (`KeyBar`, `ScanField`) | `crates/ravenrs-widgets/tests/suite/counter.rs` |
| Contratos de módulos reutilizáveis | `docs/APP-CONTRACTS.md` (estado em `docs/APP-PARITY.md`); `ModuleManifest`, `switch_off` e `GuardedObjectSpace` em `crates/ravenrs-app/src/manifest.rs` e `module.rs`; `Provider` e `EventSink` em `provider.rs`; significados de `SpaceError` em `space.rs`; kit em `crates/ravenrs-app-testkit`; pacote de exemplo `crates/ravenrs-app-requests` e dois consumidores em `examples/contracts` (fora do workspace) | `crates/ravenrs-app/tests/suite/manifest.rs`, `crates/ravenrs-app-requests/tests/contracts.rs`, `cargo test` dentro de cada `examples/contracts/*`; ferramenta `app_contracts` do `ravenrs-mcp` |
| Registros prontos | `crates/ravenrs-app-library/src/lib.rs`, palavras em `pt_br.json` | `crates/ravenrs-app-library/tests/library.rs` |
| Instalar, atualizar e versionar um app compilando na máquina de quem usa | `crates/ravenrs-app-update/src/` (`InstalledApp`, `Updater`), modelo do instalador em `install.cmd.in`; cada app só guarda o seu `InstalledApp` (ex. `examples/family-finance/src/update.rs`) e o `install.cmd` gerado | `cargo test --manifest-path camadas/telas/Cargo.toml -p ravenrs-app-update` (instalador falso em sh) e os testes `update::` do app |
| Relatório de uma lista | `crates/ravenrs-app-report/src/lib.rs`, sobre `Session::list_table` e `document_of` | `crates/ravenrs-app-report/tests/report.rs` |
| Telas geradas do modelo | `crates/ravenrs-app-ui/src/`: `shell`, `list_view`, `detail_view`, `nested`, `dashboard`, `form`, `editors`, `container`, `system`, `session` | `crates/ravenrs-app-ui/tests/suite/e2e.rs`, `relations.rs` e `center.rs`, que dirigem a aplicação inteira sem janela; o que faltar de componente vai antes para `ravenrs-widgets` |
| Exportar o que um `DataGrid` mostra | `crates/ravenrs-grid-export/src/lib.rs`, sobre `GridTable` e `ravenrs-report-export` | Widgets não conhecem relatórios; este crate é a única ponte |
| Exportar relatório para arquivo | `crates/ravenrs-report-export/src/lib.rs`, que chama os exportadores | Editor e servidor usam só esse ponto de entrada |
| Motor de relatórios | `model.rs`, `engine.rs`, `document.rs` em `crates/ravenrs-report/src/` | `docs/REPORTING.md`, `docs/REPORTING-PARITY.md` |
| Servidor de relatórios | `crates/ravenrs-report-server/src/`: `http`, `scheduler`, `store`, `cron`, `deliver` | `docs/REPORT-SERVER.md`, `crates/ravenrs-report-server/tests/server.rs` |
| Visualizador de relatórios | `crates/ravenrs-report-viewer/src/`: `lib` (`DocumentViewer`), `search`, `parameters` | `crates/ravenrs-report-viewer/tests/viewer.rs` |
| Filmes de treinamento e relato de bug | `crates/ravenrs-movie/src/`: `movie`, `project`, `composition`, `record`, `player`, `editor`, `flight` | Testes em `crates/ravenrs-movie/tests/`; filme é lista de desenho, nunca pixels |
| Editor de relatórios | `crates/ravenrs-report-designer/src/`; `tools/raven-report-designer` só o executa | `tools/raven-report-designer/tests/designer.rs` |
| Papel, colunas, bobina, comandos da impressora | `labels.rs` e `model.rs` em `crates/ravenrs-report/src/`; painel em `crates/ravenrs-report-designer/src/props.rs`, impressão direta em `thermal.rs` | `docs/REPORTING.md`, `docs/REPORTING-PARITY.md` |
| Etiqueta e cupom na impressora: ZPL, EPL/PPLB, PPLA, TSPL, ESC/POS | `crates/ravenrs-report-label/src/`: `raster`, `language`, `output`, `preset` | `crates/ravenrs-report-label/tests/`, `FONTES.md` |
| NF-e, NFC-e e sandbox, sem GUI | `crates/ravenrs-nfe/src/`; o sandbox em `sandbox/` | `REGRAS.md`, skill `ravenrs-fiscal` |
| Módulo de notas | `crates/ravenrs-app-nfe/src/`: `module`, `service`, `cupom` | `examples/mini-pdv/tests/caixa.rs` |
| Pagamentos, sem GUI | `crates/ravenrs-pagamento/src/`, atrás de `ProvedorPagamento` | `docs/PAGAMENTOS.md`, skill `ravenrs-fiscal` |
| Regras de caixa, sem GUI | `crates/ravenrs-pos/src/` | Testes no próprio crate |
| Telas de caixa, produtos e etiquetas | `crates/ravenrs-app-pos/src/`; `examples/mini-pdv` só compõe | `examples/mini-pdv/tests/`, `README.md` do exemplo |
| O que o servidor MCP indexa | `crates/ravenrs-mcp/build.rs` acha sozinho fontes e Markdown; `src/docs.rs`, `src/api.rs`, `src/server.rs` respondem; `src/feature_center.rs` lê o `tools/raven-feature-center/recursos.json` | `crates/ravenrs-mcp/tests/tools.rs`; ferramenta nova entra em `plugins/ravenrs/skills/ravenrs/SKILL.md`, que o teste confere |
| Relatórios guardados e painéis no framework | `crates/ravenrs-app-report/src/`: `stored`, `analytics` | `crates/ravenrs-app-report/tests/stored.rs` |
| Cache de compilação entre worktrees | `crates/ravenrs-xcache/src/`: `args` (o que pode ser guardado), `paths` (raízes e remapeamento), `store` (blobs, manifestos, registro), `wrapper` (consulta, restauração, compilação); ligado por padrão em `cargo xtask pr` (`RAVENRS_XCACHE=0` desliga) | README do crate (limites e plano), skill `ravenrs-check`, testes em `crates/ravenrs-xcache/tests/wrapper.rs` com o `rustc` de verdade |
| Desempenho: cenas, gate, tempos | `crates/ravenrs-perf/src/scenes/`, `perf/baseline.json`; `Ui::stats`, `RenderStats` | Skill `ravenrs-desempenho`, `docs/QUALITY.md`, `docs/PERFORMANCE.md` |
| Ferramentas do painel de diagnóstico | `crates/ravenrs-widgets-kit/src/diagnostics.rs`, dados em `crates/ravenrs-core/src/diagnostics.rs` | `crates/ravenrs-widgets/tests/suite/performance_tools.rs`, `docs/PERFORMANCE.md` |
| Playground e interpretador | `crates/ravenrs-live/src/` (`eval`, `bridge`, `registry`); `#[expose]` em `crates/ravenrs-live-derive`; `LiveRunner` e adaptadores em `crates/ravenrs-widgets/src/live.rs` | `scripts/gen-live.py` depois de componente novo (gera `live_list.rs` em widgets, lendo também os crates `ravenrs-widgets-*`, e em movie, app e app-ui); o que não der para gerar fica à mão em `live.rs` de cada crate; `examples/component-gallery/live-pending.txt`; `crates/ravenrs-live/tests/eval.rs`, `crates/ravenrs-widgets/tests/suite/live.rs` |
| Baixar projeto do playground | `crates/ravenrs-project/src/lib.rs` (`Project`: Cargo.toml, lib, main, página, seed, `.zip`); `Playground::download` em `crates/ravenrs-widgets-chat/src/playground.rs`; `sample_project` em `examples/component-gallery/src/samples/mod.rs` | `crates/ravenrs-project/tests/project.rs`; `examples/component-gallery/tests/suite/projects.rs` (`--ignored`, roda no `cargo xtask release`) |
| API web do framework | `crates/ravenrs-app-server/src/`: `lib` (`ApiService`), `json`, `openapi`, `http` | `crates/ravenrs-app-server/tests/api.rs`, seção "A web API" de `docs/APP-FRAMEWORK.md` |
| Telas sobre a API | `crates/ravenrs-app-remote/src/`: `lib`, `transport`, `gate` | `crates/ravenrs-app-remote/tests/remote.rs`, com transporte imediato e tardio |
| Bancos do framework | Comum em `crates/ravenrs-app-sql/src/lib.rs`; cada banco é um `SqlBackend` em `ravenrs-app-sqlite` e `ravenrs-app-postgres` | Testes do PostgreSQL pedem `RAVENRS_POSTGRES_URL` |
| Ícones | `scripts/gen-icons.py` regenera a fonte e o `IconName` | Não edite `icon_set.rs` à mão |

Ao entregar ou adiar algo, atualize a tabela de status em §11 do `ARCHITECTURE.md`. Foi a parte que mais ficou defasada.

## Fronteiras a preservar

Estas regras são o que mantém o projeto testável e portátil, por isso vale parar e discutir antes de quebrar qualquer uma:

- **Os widgets são camadas.** Base (`ravenrs-widgets-base`) ← kit (`ravenrs-widgets-kit`) ← uma família por crate ← fachada (`ravenrs-widgets`). Família não depende de família: o que duas precisam desce para o kit ou a base. `scripts/check-widget-layers.py` e `scripts/public-api.py --check`, no `cargo xtask pr`, conferem.
- **O repositório é feito de camadas** (`camadas.toml`, #1080): núcleo; os motores leves que só usam o núcleo (fluxos, fiscal-motores e rede, F5 #1096); widgets, plataforma, documentos, app, serviços, telas, fiscal (as telas fiscais), automação, ia-video, infra, vitrine, Raven Pennyworth e apps, nessa ordem. Um pacote só usa a própria camada e as de baixo, também em `[dev-dependencies]`. Pacote novo entra numa seção de `camadas.toml` no mesmo PR; `scripts/camadas.py check` recusa pacote sem camada e aresta que sobe. Cada camada é um workspace Cargo próprio. As 13 da biblioteca ficam em `camadas/<nome>/Cargo.toml`, com os membros em `crates/` (F3 #1086); os apps, a vitrine e o Raven Pennyworth nas pastas deles (F1 #1084, F2 #1085); a raiz é a camada da infra, W14 (F4 #1087), e o `cargo xtask` só roda dela; a publicação segue a ordem das camadas (`camadas.py publicacao`). O desenho no Claude Design (canvas "RavenRS — mapa das camadas": torre, arquitetura e "Onde entra um componente novo") é o padrão para componente novo. Para trabalhar num crate: `cd crates/<crate> && cargo test`, ou da raiz `--manifest-path camadas/<camada>/Cargo.toml -p <crate>`. O `-p` na raiz só acha a infra e o que ela usa. Um motor sem tela que só usa o núcleo vai para uma camada leve, perto do núcleo, nunca para junto dos pesados do mesmo tema: `camadas.py pesos` avisa o pacote solto numa camada cara. A tabela "onde abrir o editor" está no `ARCHITECTURE.md`; `scripts/camadas.py` lista e mantém tudo em dia (skill `ravenrs-check`, "Workspaces separados").
- **Widgets e renderer só se encontram no `Scene`.** `ravenrs-widgets` nunca toca a GPU e `ravenrs-render` não conhece widgets. Assim os testes de widgets rodam sem GPU e o renderer continua substituível.
- **`ravenrs-criteria` não depende de nada do RavenRS** e não recebe nada específico de um módulo. Filtros, regras de segurança e um futuro framework de aplicações vão usar a mesma linguagem.
- **Lógica útil a mais de um motor vai para um crate compartilhado, nunca para uma cópia.** `ravenrs-criteria`, `ravenrs-graphics` e `ravenrs-report-export` não conhecem quem os chama. Antes de escrever lógica num motor, procure se outro já tem.
- **`ravenrs-report` não depende de GPU nem de janela**, porque também roda em servidores. Layout gera um `Document` uma vez, e visualizador e exportadores desenham esse mesmo resultado.
- **O motor fiscal não tem GUI.** `ravenrs-nfe`, `ravenrs-pagamento` e `ravenrs-pos` não conhecem `ravenrs-app`. A tela fica em `ravenrs-app-nfe` e `ravenrs-app-pos`, e `examples/mini-pdv` só compõe.
- **O sandbox é um `Transport`.** O emissor monta os mesmos bytes e chama os mesmos endereços, sem caminho especial. O mesmo vale para o simulador atrás de `ProvedorPagamento`.
- **O editor de relatórios é o único editor de layouts.** Cupom, DANFE e etiqueta são relatórios guardados. Faltou algo? Entra em `ravenrs-report` e `ravenrs-report-designer`, nunca num editor à parte.
- **Impressora entra só por `ravenrs-report-label`.** `ravenrs-report` guarda o que imprimir (`Report::printer`, `ControlKind::PrinterCommand`, `Item::BarcodeMark`) e não conhece nenhuma linguagem de impressora.
- **Produção fiscal está bloqueada no código.** `Ambiente` não tem produção. Liberar é decisão do dono, depois de homologar.
- **Tudo que não é cola de plataforma compila para `wasm32-unknown-unknown`:** sem threads, sem `SharedArrayBuffer` e sem bloquear. Fontes são embutidas, porque o navegador não expõe as do sistema.
- **Estado é de uma thread só:** `Rc` e `RefCell`, sem travas. Fontes de estado não mantêm observadores vivos.
- **Nada roda entre frames.** Um app ocioso não consome CPU nem GPU, então frames só são pedidos quando a UI é invalidada.
- **Componentes usam só a API pública** (`View`, `Component`, `BuildCx`), e os de terceiros têm os mesmos poderes.

## A casa segue o padrão

Os módulos próprios, como o editor de relatórios, servem de exemplo para quem usa o framework:

- Use os componentes de `ravenrs-widgets` e os tokens. O que faltar entra antes na biblioteca, e só depois é usado no módulo.
- Evite `Paint::Quad`, `Paint::Custom`, cores literais e medidas soltas. A exceção é conteúdo de documento ou superfície de edição, como o papel do relatório, e mesmo assim as cores vêm de tokens.
- O produto de referência orienta o comportamento, mas a implementação é própria. Não copie código nem documentação de lá ou de outros projetos, e não cite o nome dele em nada que vai para o repositório: descreva o recurso pelo que ele faz.

## Convenções

- Código, rustdoc e documentos do repositório ficam em inglês.
- `unsafe` é proibido no workspace; `unwrap()` e `expect()` só em testes.
- API pública: builders que recebem e devolvem `self`, `Binding<T>` para valores editados, closures para eventos, rustdoc em todo item público.
- `wasm-bindgen` é fixado com `=` e precisa bater com a CLI usada em `cargo xtask web`.

## Como verificar

Durante o trabalho, rode só o que a mudança afeta:

```bash
cargo test --manifest-path camadas/widgets/Cargo.toml -p ravenrs-widgets
```

```bash
cargo clippy --manifest-path camadas/plataforma/Cargo.toml -p ravenrs-platform-web --target wasm32-unknown-unknown -- -D warnings
```

O portão são as checagens do `cargo xtask`, porque o projeto não tem CI hospedado (skill `ravenrs-check`). `cargo xtask lint` itera rápido, sem testes (rustfmt, conferências baratas e clippy dos alterados). `cargo xtask dev` confere os pacotes alterados, com testes, antes do commit. `cargo xtask pr` é o gate do PR: formatação, clippy em tudo o que a mudança atinge e testes dos pacotes alterados e dos dependentes diretos. `cargo xtask release` roda antes de publicar e cobre clippy em desktop e wasm32, todos os testes com as imagens de referência, documentação e builds web.

Mudança visual intencional exige regenerar as imagens de referência e revisar o diff dos PNGs. A cena que precisa de um gesto antes da foto (abrir um menu, parar o ponteiro sobre um botão) leva um passo de preparo como quinto argumento do `visual!`, com o relógio parado e o movimento reduzido; a que já existe no RavenComponentBook usa a história dele (#774):

```bash
RAVENRS_UPDATE_GOLDEN=1 cargo test --manifest-path camadas/plataforma/Cargo.toml -p ravenrs --test suite visual::
```

Para ver no navegador, gere com `cargo xtask web <exemplo>` e use as configurações `gallery-web` e `designer-web` de `.claude/launch.json`.
