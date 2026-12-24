# Feature center

Every feature of the application framework, one small demonstration each, in the navigation by what it shows. Each list says what it is there to show and what to try. It is how to see what the framework does, how to review its screens, and how to know it all still works.

```bash
cargo run --manifest-path tools/raven-feature-center/Cargo.toml
```

```bash
cargo xtask web raven-feature-center && python3 -m http.server -d tools/raven-feature-center/web 8099
```

On the desktop it keeps its records in SQLite, in `RAVEN_CENTRO` or a file in the temporary folder, so delete that file to start over. In the browser it keeps them in memory and starts over when the page reloads.

## Signing in

These accounts exist only here. The password of all three is `raven-demo`.

| Name | Role | What to notice |
|---|---|---|
| `ana` | Administrators | Everything, with Administration: users, roles, the audit trail and the model editor |
| `bia` | Vendas | Reads every document, sees no cost, and changes only her own |
| `caio` | Leitura | Only reads, does not see ana's documents or the Audit group, and has one action taken away |

## What is here

| Group | Demonstrations |
|---|---|
| Básicos | `Button`: emphasis, sizes, icons, accessible names and descriptions, disabled/loading/selected states, width and keyboard activation. `Text`: the full type scale, custom size/weight/color, alignment, truncation and reactive bound/dynamic content. `Toggle` (Chaves): with a label, compact, with only an accessible name for a cell of a grid, disabled and read only. `InputOtp` (Código de verificação): digits only, the code complete once, and the boxes locked while it is verified, keeping what was typed. `Checkbox` (Caixas de seleção): plain, a select all that shows mixed over its children and checks or unchecks them all, an answer that may be unknown (unknown, yes, no), labels lined up in a column, disabled and read only. `Card` (Cartões): its inside space, corners, fill, hairline and shadow, a card that is clicked, the one chosen of a group, the compact one of a dense panel, and the tones that tint its surface and hairline. `Canvas` (Tela de desenho): a box drawn by hand, still or as time passes in the colors of the theme, with a size or what is left of its row. `Avatar`: initials on a color from the name, sizes, a picture, a ring for the chosen one of a row, and the circle or rounded square, with the picture cropped to it. `DropdownMenu` (Menus): items with an icon, a key, a check mark, a view at the end or a submenu, one off that says why, a destructive one, separators, titled sections and a header, opened from a button in four styles and sizes, from only an icon, from any view (the account at the foot of a sidebar) or by the app. `CommandPalette` (Paleta de comandos): every command of an app in one searchable list, by group, with icons and keys, a list of sessions that scrolls under the search, its own words in the search, a key of its own, and a wider one with no strip of keys that only the app opens. `RadioGroup`, `SegmentedControl` and `Slider` (Escolhas): one choice among a few with an option that cannot be chosen, segments with and without icons, a value along a range with marks, its value shown, a neutral point and a colored track, each also read only and off. `MaskedField` (Máscaras): a phone whose ninth digit may stay empty and says when it is complete, a CPF kept with its pattern, a color with a rule of its own for hex digits and a placeholder, a plate read only and off, and a contact's phone that a form sent halfway says is not finished. `Calendar`, `DatePicker`, `DateRangePicker`, `TimePicker` and `DateTimePicker` (Datas e horas): a day, a period and a time with limits, a holiday that cannot be picked and why, ready-made periods, the column's width, and each also read only and off; `DateTile` on the same page: a day in a small block, neutral, in the accent, larger, and outlined over a band. `Tooltip` (Dicas): a few words over a control by the pointer or the keyboard's focus, the key that does the same, a wait before it shows and a moment after it goes, over a disabled button too, and Escape that hides it. `Select` (Listas de escolha): an option by position or by value, the name screen readers announce, four sizes, a search box, a fixed width or the column's, an icon before the value, off and read only. `SplitPanes` (Painéis divididos): panes side by side or stacked with a bar between each two, limits, the sizes the app keeps and saves when a bar stops, a pane hidden and shown again at its size, and panes that fold to their edge with an arrow and come back; `SplitHandle` on the same page: the bar alone over a size the app holds, with limits, the usual size back on a double click, and its line lit |
| Validação | Rules of every kind, warnings and notes, checking on leaving a field |
| Aparência condicional | Colors, enabled and visible, on fields and actions; the numbers above the list, its ways to see it as chips and the button that opens each row (Abrir registro, Ver registro for whom only reads); words of the screens replaced by key, and keys of the center's own ("Dizer olá"); Catálogo de textos (`Catalog`): what each language has of its own, what falls back on English, and texts put on top from JSON, another catalog or one by one |
| Actions | Simple, with a question, with a value, with a choice, with a window, an address, by criteria, inside a form, messages, one that runs in the background, and "Fechar e dobrar", declared with no code |
| Editores de campo | Every kind of field, where each one goes (Onde cada campo aparece), and fields that come from the model |
| Listas | Chart, month, timeline and tree; variants and filters; editing on the list; many rows; a panel written in code (Painel em código) and one declared over a Rust struct (Vendas por mês) |
| Relações | Lists that belong to a record, link and unlink, a filtered reference, cloning |
| Temas | The token editor, changing the whole application at once |
| Kit | `Receipt` (Cupom): the receipt of a sale on the screen, empty with its own text, a line added at a time with how many at what price, the subtotal, a discount row and the total in a band. `ExpressionEditor` with every feature: fields and parameters offered, the lines shown, and the preview over a sample order, a result or why it failed. `ParameterForm` with every feature: a schema of text, number, yes or no, choice, a field shown in one mode, an expression, a group, a list of headers, pairs of a name and a value, a JSON in a `CodeEditor` that says where it is wrong (`json_editor`), and options of the account that arrive, load or fail, and a form inside a dialog that gives back each change at once, with no Aplicar (`live`) |
| Kit | `Tabs` (Abas): a view per tab or the bar alone, underline and segmented, three sizes, the bar kept from changing, and six channels in a narrow column with the tabs that do not fit in a menu at the end of the bar. `ExpressionEditor` with every feature: fields and parameters offered, the lines shown, and the preview over a sample order, a result or why it failed. `ParameterForm` with every feature: a schema of text, number, yes or no, choice, a field shown in one mode, an expression, a group, a list of headers, pairs of a name and a value, a JSON in a `CodeEditor` that says where it is wrong (`json_editor`), and options of the account that arrive, load or fail, and a form inside a dialog that gives back each change at once, with no Aplicar (`live`) |
| Listas e árvores | `Chronology` (Cronologia): the milestones of a member down a line, each with its date, a mark in its tone joined to the next, a title, a detail and a badge, opened by a click or Enter and gone through with the arrows (`new`, `label`, `on_open`; `ChronologyItem::new`, `detail`, `badge`, `tone`); `DataInspector` with every feature: orders as table, tree, JSON and schema, the item and field chosen kept between them, absent told from null, a 19-digit number exact, five thousand rows cut with a notice; Log de build, a `LogView` over a `LogBuffer`: ANSI colors, follows the end, search, stages that fold, a line pointed at by its number, and a long line that runs on as in a terminal, with the list scrolling across |
| Conversa e código | `Chat` (Conversa): the text before the first message and its examples, sending by Enter, by the button or by an example, an answer on its way that the button and Escape interrupt, and an answer with marks, a link, a document and a button to hear it. `CodeEditor` (Código-fonte): Rust, TOML, JSON, shell and plain text, the error of a JSON marked and said by itself, line numbers, read only, the caret read and moved from outside, undo from a button, suggestions, tips and going to a definition answered by the app, 20,000 names searched by their start, by any part and by the parts of the name with a limit that says how many stayed out, and an output that follows its end |
| Gráficos e fluxos | `FlowCanvas` with every feature (options, rules, events, check, run, export, connections as cables), `FlowLibrary` with its files and templates (a form that asks for their parameters, a preview that follows the typing, and a template made of the open diagram), and `CablePlug` in eight uses (flow, processes, a rack, a switchboard, a synthesizer, a network rack, matching columns, a tip tied to a button) and a lab with every knob. `CABLE_SNAPSHOTS=<folder> cargo test --manifest-path tools/raven-feature-center/Cargo.toml --test cabos -- --ignored` draws each with the GPU into PNGs. `PatchPanel` in three uses: the back of a rack with a front that turns around, a switchboard whose cords go home and work in pairs, and a panel with its own rule |
| Atualização | `NewsDialog` of `ravenrs-app-update` (feature `ui`): the news of an example app with a newer version, the one installed and an older one, opened on the version running, on the newest and as the details of a failed update, with the version button and the notice of the status bar every RavenRS app shows | `ServiceSpec` and `ServiceManager` (Serviço do sistema): the unit of systemd, the plist of launchd and the task of Windows of the example app, with and without the memory limit, for a user or the whole system, the commands each would run to install, see and remove it, in a dry run, and the command and address read back from the installed file.
| Básicos | Cores e temas (`ColorPair`, `ColorPicker`, `ColorSwatch`, `SwatchGrid`, `ThemeSwitcher`); Ligações e posição (`Anchor`, `Link`, `NinePointAnchor`, `QuarterTurn`); Rolagem (`ScrollView`, `ScrollScene`, `ScrollLinked`, `ScrollEdgeArrow`, `Sticky`, `Carousel`); Avisos (`Alert`, `Toaster`, `Badge`); Camadas por cima (`Dialog`, `Sheet`, `Popover`, `HoverCard`, `HelpTip`); Menu de contexto (`ContextMenu`); Números ao vivo (`CountUp`, `Ticker`); Espera e abertura (`Spinner`, `Skeleton`, `SplashScreen`); Ícones e grupos (`IconButton`, `ButtonGroup`, `ToggleButton`, `ToggleGroup`, `Kbd`); Campos de texto (`TextField`, `FormField`, `Label`); Favoritos (`FavoriteToggle`); Lista com busca (`Combobox`); Números e páginas (`Stepper`, `ZoomControl`, `Pagination`); Grade e camadas (`Grid`, `ZStack`, `Spacer`, `Nothing`); Seções e cabeçalhos (`PageHeader`, `Section`, `PropertyRow`, `GlassCard`, `Divider`, `Footer`); Dividir e recolher (`Splitter`, `Collapse`); Barras da janela (`Menubar`, `ToolRail`, `StatusBar`); Ícones e fotos (`Icon`, `Image`, `AspectRatio`) |
| Kit | Arquivos e imagens (`DropZone`, `FileUpload`, `ImageField`); Busca e etiquetas (`LookupField`, `ModelPicker`, `ScanField`, `TagBox`); Construtor de filtros (`FilterBuilder`); Passo a passo e confirmação (`Wizard`, `ConfirmDialog`); Temas e aparência (`ThemeEditor`, `ThemePicker`, `QuadField`); Barras de ferramentas (`Toolbar`, `FloatingToolbar`, `SplitButton`, `KeyBar`, `ShortcutHintBar`, `ShortcutSheet`); Destaques (`Dot`, `EmptyState`, `HeroBanner`, `IconTile`, `OverlayBadge`, `ShimmerText`); Etapas e medidores (`StepIndicator`, `StepBadge`, `MultiProgress`); Notas da versão (`ReleaseNotes`, `CodeBlock`, `DaySeparator`); Campos de formulário (`FormLayout`, `NumberField`, `TextArea`, `InlineRename`, `Rating`, `ValueSlider`); Menu lateral e caminho (`Sidebar`, `SidebarBrand`, `Breadcrumb`, `Accordion`, `Disclosure`); Tabelas e cartões (`Table`, `CardView`, `TileLayout`); Velocímetro e luzes (`Speedometer`, `LedBar`) |
| Listas e árvores | Árvores e arquivos (`TreeView`, `FileBrowser`); Listas longas (`VirtualList`, `SortableList`); Documentos abertos (`DocumentTabs`, `PagedDocumentView`); Repetição (`RecurrenceEditor`) |
| Grade | `DataGrid` in four uses: sales to select by key, group, filter, search, edit (a negative number of licenses is refused) and act on row by row, with add and delete; accounts whose entries open below the row, exported as CSV or as a file and counted as shown; a grid with its own stripes and lines beside one with no data; and five million rows that stay on a made-up server, scrolled and in pages |
| Gráficos e fluxos | Gráficos (`Chart` of every kind, `ChartCard`, `AreaChart`, `BarChart`); Diagrama de Sankey (`SankeyChart`); Código de barras (`Barcode`); Painéis do fluxo (`FlowToolbox`, `FlowInspector`, `FlowLayers`); Pista (`TrackMap`); Partículas (`ParticleField`) |
| Conversa e código | Texto rico (`RichText`, `FloatingPanel`); Anexos e áudios (`AttachmentStrip`, `AudioPlayerButton`, `SelectionBar`); Código que executa (`Playground`) |
| Imagem e animação | Recortar e girar (`CropOverlay`, `Protractor`, `RuleOfThirdsGrid`, `TransformHandles`); Seleção e medida (`Marquee`, `RubberBand`, `Ruler`); Cor e tons (`ColorWheel`, `CurveEditor`, `Eyedropper`, `Histogram`); Animação (`Lottie`); Ver imagens (`CompareView`, `ImageLightbox`, `Minimap`). The pictures are drawn in code, so the pages need no files |
| Doca e faixa | `DockArea` in three uses: an editor whose documents stay in the center, with a document that will not close while unsaved, one that closes for good, a badge on a tool, the sides as rails when the area is narrow, the arrangement kept as text and restored, and the first one back from the menu; a photo desk where anything goes anywhere, between two panels too, floats in a window of several, opens in a window of the system or hides at an edge; and a fixed page of columns that only the app opens and closes. `Ribbon` over a report: the app menu, quick access, large, small and icon-only commands, toggles, a drop-down, a command turned off, a dialog launcher, the contextual page of a table, the search and the open page |
| Sem armazenamento | A form with no storage behind it |
| Estados e lembretes | A state machine whose approved records are locked until reopened; a reminder that comes up 30 seconds after opening; and Solicitações (`RequestsModule`, `Step`), requests decided step by step, with a role lent for an hour |
| Segurança | The same documents as each of the three people; a column the role may not read says it is restricted, and the list tells that role what it does not see. Entrada pela empresa (`ExternalSignIn`, `Claims`, `SignInAction`, `SecurityContext`): a portal with a door of its own, entered by the login of a company, and the same session driven in code |
| Auditoria | Each mode side by side, a field left out, changes in collections |
| Acessibilidade | Names and descriptions for screen readers from the model, the focus order of a form, an action that says its keys and announces what it did; and Auditoria de acessibilidade (`Audit`), the audit of the tests run from the screen over a small shop |
| Aplicação | Registro: a record of an entity, `Object`, made from its values, with each field read in the type a screen needs and empty alike when it is missing or of another type, changed, cut to some fields and without the paths a query followed (`from_values`, `entity`, `values`, `get`, `text`, `number`, `integer`, `cents`, `date`, `key`, `set`, `keep_only`, `without_paths`). Entrada segura: `SecuredApp` inside the page, over its own database: a password policy of its own refusing the first administrator in its words, three wrong passwords and even the right one waits, the session that goes back to the door after two minutes with nothing done, a door arranged by the page with a view beside it and a button that starts it over (`password_policy`, `lockout`, `idle_timeout`, `door`, `aside`, `sign_in_action`, `role`, `merge`, `temporary_access`, `language`, `into_view`); the rest of `SecuredApp` is the center's own door |
| Aplicação | Versão do registro: two people on the same document, the first keeps it and the second, still on the version read before, is refused with `SpaceError::Outdated`; around it, what `EntityInfo` and `FieldInfo` declare and work out (`row_version`, `row_version_field`, `version_of`, `typed_key`, `in_list`, `in_detail`, `in_lookup`, `wide`, `autofocus`, `accepted`, `most_bytes`, `non_cloneable`, `form_columns`, `list_criteria`, `field_named`, `schema`, `compute`, `strip_calculated`, `appearance_of`) |
| Servidor | API web: the options of the web API, `ApiOptions`, with the origins a browser may call from and how many threads answer at the same time and the live channel, with an event published on it and the webhooks of other services let in with no token, with their headers (`new`, `allow_origin`, `workers`, `live`, `open`, `pass_header`); desktop only |
| Servidor | Serviço da API: the service of the web API, `ApiService`, each feature asked through `handle` as a request from outside: signing in with the lifetime of a session and the limit of tries, a guest let in by an invitation (`authenticator`), a device that stays signed in with a cookie that turns at each use, and the first access of a server with nobody in it, a key for another system made, used and revoked with the application hearing of it, a setting per person, an endpoint, a signed webhook, the description with its title and an entity hidden, how roles add up, the words of the rules, the audit, and a route that changes while it runs (`fallback`, answered with `ApiResponse::raw`) (`new`, `title`, `rule_words`, `role_merge`, `audit`, `authenticator`, `hide`, `session_lifetime`, `sign_ins_a_minute`, `remember_days`, `access_lifetime`, `refresh_leeway`, `first_access`, `on_key_change`, `setting`, `webhook`, `endpoint`, `fallback`, `handle`; `ApiRequest` whole: `new`, `bearer`, `cookie`, `client`, `header`, `query`, `json`, `bytes`); desktop only |
| Servidor | Mover para outro banco: a stamped backup of the tenant T1 (`BackupStamp` with `new`, `tenant` and `version`; `Backups` with `save`, `inspect`, `copies_in`, `keep`, `keep_copy`, `copies` and `restore`), read with `Backups::export` and moved into a new database by `TenantImport` (`new`, `audit`, `run`), compared table by table and written in the audit trail; refused to an operator and to the database of T2; desktop only |
| Balcão | Dados da loja, a record that is one of a kind and opens on its form, and Caixa de exemplo, a counter window with its notice and function keys inside the center, and PDV de exemplo (`Caixa` of `ravenrs-app-pos`), a point of sale that scans, charges a card and issues the note at the sandbox, desktop only (`cargo run --manifest-path tools/raven-feature-center/Cargo.toml -- caixa` opens it on its own) |
| Registros prontos | Pessoas, Organizações, Eventos, Tarefas, Anotações, Arquivos, Países and Endereços from `ravenrs-app-library`, with their rules |
| Modelo | O modelo por dentro: what code reads of the model (`ModelNode`, `TargetScope`, `RecordAction`, `Query`), an entity checked, calculated values and what the appearance rules say in each view |
| Telas em código | Aplicação em código (`App`, `NavigationCount`): another application inside this one, kept in two ways. Janela montada à mão (`AppShell`, `ActionContainer`, `ActionButton`): a window with a template of its own. Peças de uma tela (`ListView`, `EntityPane`, `PaneWords`, `EntityForm`, `FormText`) |
| Dados e servidor | Banco em memória (`MemoryDatabase`); Cópias de segurança; Mapeamento SQL (`SqlBuilder`, `TableMap`); Postgres e PostgREST (`PostgresOptions`, `PostgresBackend`, `PostgrestBuilder`, `ResourceMap`), against a server made up in code, or a real one with `RAVEN_POSTGRES_URL`; Integrações (`Dispatcher`, `Event`, `Webhook`). Those that need a file, a network or a thread show only on the desktop |
| Módulos | Módulos e manifestos (`ApplicationBuilder`, `ModuleManifest`): two modules put together over a host the switches describe, or refused saying why |
| Relatórios | Reports people design and keep, and panels |
| Administração | Users, roles, the audit trail and the model editor, for `ana`; Trocar senha, for everyone |

## Opening it another way

The same center opens in four modes, with the same parameters on the command line (`--name value`) and in the address of the page (`?name=value`). None of them takes an address: they only choose what is on the screen (#587).

| Parameter | Values | What it does |
|---|---|---|
| `modo` | `completo` (default) | The whole center, after signing in, in SQLite on the desktop and in memory in the browser |
| | `vitrine` | The same, always in memory, with ana filled in at the door and a notice that it starts over: the site's demonstration |
| | `componentes` | Only the pages of the components, with no sign-in and no application framework |
| | `playground` | The examples, to edit and run |
| `pagina` | an id | The page it opens on: a view (`AuditFull_ListView`) or a dashboard of the center, or a page of a component (`CablePlugDemo`). In the playground, the example it opens on |
| `componente` | a name | In the playground, the example of that component on its own (`Button`) |
| `incorporado` | (no value) | In `componentes`, only the page, to sit inside another page |
| `tema` | `escuro`, `claro`, `vidro`, `sala-escura` | The look |
| `idioma` | `pt-BR`, `en` | The language of the screens |

```bash
cargo run --manifest-path tools/raven-feature-center/Cargo.toml -- --modo vitrine --pagina AuditFull_ListView
```

```bash
cargo run --manifest-path tools/raven-feature-center/Cargo.toml -- --modo componentes --pagina CablePlugDemo --incorporado --tema claro
```

On the web, `index.html?modo=componentes&pagina=CablePlugDemo&incorporado`. A wrong value is refused, saying what it takes; a name it does not know in the address is left alone.

What goes in the build is chosen by Cargo features: `app`, the center, its storage and its web API; `widgets`, the pages of the components; `playground`, the examples. All three are on by default. The pages of the site take less:

```bash
cargo xtask web raven-feature-center --no-default-features --features widgets,playground
```

## Over a web API

```bash
cargo run --manifest-path tools/raven-feature-center/Cargo.toml --bin api
```

The same center, with the same roles, people and audit trail, answers as a web API on `127.0.0.1:8090`, in memory or in the SQLite file given after `--`. It prints the address of its OpenAPI document. Sign in at `/api/auth/token` with the accounts above. To let a page on another origin call it, set `RAVEN_API_ORIGIN` to that origin.

The center can also be the window of that server: build it with `RAVEN_API_URL=http://127.0.0.1:8090`, and it signs in there and reads every record from there. The address comes from the build and never from the page, so no link can send a password somewhere else. In the tour, `over_a_server_the_counter_window_has_its_control_too` opens the window over a server in memory.

## It is also the test

`tests/suite/tour.rs` goes through all of this, as each of the three people, in memory and in SQLite.

Every component of the library is shown here, with every feature (#579). A component that is new or changes gets its page in the same pull request: the skill `ravenrs-feature-center` says how. `recursos.json` lists each component, the page that shows it and the features it calls. `scripts/feature-center-coverage.py` checks that list against the code, and `cargo xtask pr` runs it. In `tests/suite/accessibility.rs`, `every_demonstration_has_a_step_in_the_tour` checks that every page of the navigation has a step in the tour.

## End-to-end tests (Raven Test Studio)

The scenarios of this tool are in `tests/e2e/`, as `.raventest` files the Raven Test Studio reads: in the showcase, in memory, Ana is filled in at the door; it signs in, goes to the buttons, counts an activation and pins. The test session opens the showcase (`--modo vitrine`), so nothing goes to the SQLite file of the whole center. The tool brings them (`SCENARIOS`), and `tests/suite/scenarios.rs` plays them on every `cargo test`.

```bash
raven-test-studio --project tools/raven-feature-center --run-all --no-cache --format json --out target/e2e/raven-feature-center
```

The tool answers the Studio when opened with `--e2e-serve`, with no window; its name on the channel is "Raven Feature Center" (`[package.metadata.ravenrs.e2e]` in `Cargo.toml`).

