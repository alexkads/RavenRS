# Application framework parity

What exists of the behavior documented for model-driven application frameworks, and the step that brings the rest. ✅ works, 🟡 in part, ⬜ planned. See [APP-FRAMEWORK.md](APP-FRAMEWORK.md), and [APP-CONTRACTS.md](APP-CONTRACTS.md) for what reusable modules have to honor and the scenarios that prove it.

The [ravenrs-app coverage assessment](APP-COVERAGE.md) examines recurring business
workflows, capability scores, remaining integration work, and consumption through
the existing MCP and CLI. Its scores apply to the stated audit revision and do not
replace the API statuses and adapter guarantees below.

| Area | State | Step |
|---|---|---|
| Records declared by attributes, or at run time | ✅ `BusinessObject`, `EntityInfo` | |
| Application model in layers, with differences in JSON | ✅ `ModelLayers`, `Diff`, `ModelStore` | |
| Generated lists, lists to pick from, forms and navigation | ✅ `generate_model` | |
| Model editor at run time | 🟡 `ModelEditor`: a tree with its settings, one layer, the person's own. Adding nodes and other layers are not there; measured against plain differences before going further | |
| Unit of work | ✅ `ObjectSpace`, `MemoryDatabase` | |
| SQLite, on a managed schema or tables that exist | ✅ `ravenrs-app-sqlite`: filters in the database with bound values, words for what it refuses. | |
| A list beside its form, inside a screen of the app | ✅ `EntityPane`, in use in the registers of `examples/family-finance` | |
| Simple, popup, single-choice, parametrized and URL actions | ✅ `Action`; a popup shows a list to pick from or a form to fill in, and a parametrized action reads what is typed as the kind it asks for | |
| Action scope, selection dependency and target criteria | ✅ `TargetScope`, `Selection`, `CriteriaMode` | |
| Mapping actions to containers in the model | ⬜ by category for now | |
| Actions inside a form's layout | ✅ `ActionCategory::InForm`, `EntityInfo::form_actions` | |
| Actions on each row of a generated list | ✅ `ActionCategory::InRow`: a button at the end of each row, on only where `target_criteria` holds (`Action::fits`), run on that row's record by the same path as the others; gone for whoever lacks the operation it `requires` | #865 |
| Messages from actions | ✅ `ActionContext::message`: kind, duration, a button and what runs once it is gone | |
| Actions whose work runs in the background, with progress and cancel | ✅ `Action::background`, `JobContext`; the window shows the bar and Cancel, lists read again as records come | |
| View and window controllers, frames, modules | ✅ | |
| Templates | ✅ `FrameTemplate`; `MainTemplate` and `CounterTemplate` built in, chosen with `App::counter` | |
| Notices from a module, on every window, that cannot be dismissed | ✅ `Module::notices`, `Notice`; no template can leave them out | |
| Work in the background, with progress and canceling | ✅ `Session::run_background`; its result comes on the screens' thread, and on the web it runs in line. `family-finance` and `ravenrs-ai` still have their own threads | |
| A record that is one of a kind, such as settings | ✅ `EntityInfo::singleton`, which opens on the form | |
| Numbers that follow each other | ✅ `next_number`, in the unit of work, so a rollback gives the number again. Two programs on one SQLite file are not covered | |
| Work kept to pick up later | ✅ `save_draft`, `drafts`, `take_draft`. The payload is text its owner reads back | |
| Use from the keyboard: F keys, Alt and a letter, a bar of keys, a list of keys | ✅ `Action::hotkey`, `KeyBar`, `Session::show_shortcuts`. Tested with no window; Windows and Linux keyboards not tried by hand | |
| Locking a window without ending the session | ✅ `Session::lock`, with a check the application gives. Not a security boundary on its own | |
| A look of its own for an application | ✅ `App::theme` | |
| Exact decimals in a record | 🟡 `rust_decimal::Decimal` as a field type, exact up to 6 places. Records still hold a number, so criteria and SQL see the number | |
| Field editor for a barcode | ✅ `Gtin`, which checks the digit while typing | |
| Printing a stored report straight to a printer | ✅ `render_stored_report`, `send_to_printer`, and "Impressora direta" in the designer. Never printed on a physical printer | |
| List views | 🟡 `ListView` over `DataGrid`; search, filters, sorting, grouping, column menu, summaries and export are the grid's own | |
| Editing on a list, with the rules checked | ✅ `list_editable`: refused values stay open and say why, and a cell that fails shows it. Plain values only, on lists that hold their records | |
| Data access modes | 🟡 `DataAccess`: `Client`, `Server` and `DataView`. Nothing like instant feedback, since `Server` already answers through a callback | |
| Detail views and layout | ✅ `DetailView`; pictures, files and collections have real controls | |
| A form in a window, kept by the application's own rules | ✅ `EntityForm`, in use in the transactions, bills and plans of `examples/family-finance` | |
| References: picked from a list or looked up, filtered by the record being edited | ✅ `Select` editor, `lookup_filter`, `none_caption`, `LookupField` | |
| Property editors by kind, replaceable | ✅ `EditorRegistry` | |
| Save, cancel, new, delete, refresh, back, moving between records | ✅ `SystemModule` | |
| Dashboards | ✅ `DashboardInfo`, `DashboardView`: views and controls, each in its own frame | |
| Lists inside a form, link and unlink | ✅ `FieldKind::Collection`; what links is kept right away, in a unit of work of its own | |
| View variants | ✅ `ViewVariant`: a filter and columns each, with the choice in the person's layer | |
| Lists of many rows | ✅ `ListView::remote`, over `RemoteRows`, continuing from the last key when nothing asks for another order | |
| Validation: required, range, pattern, text and value comparison, criteria, is true, unique, unique together, exists, referenced, custom; contexts; target criteria | ✅ `Rule`, `validate`; forms and delete check it, actions name their contexts, and `checks_on_leave` speaks as a field is left. Contexts in collections are planned | |
| Soft validation and message templates | ✅ `Severity`: a warning asks and lets people go on, information leaves a note on the field; `{field}` and `{reference.field}` in messages | |
| Conditional appearance: font, back, bold, enabled, visible; on items, layout and actions; by criteria or function; by priority | 🟡 `AppearanceRule`. On a form, a font color reaches the caption, not the value inside the editor; a group's caption takes no color | |
| Reports of a list | ✅ `ravenrs-app-report`: an action that lays out the list and shows it in the viewer | |
| Reports kept as records, designed inside the application, over entities, with parameters and permissions | ✅ `StoredReportsModule`, `Designer::embedded`, `ShowInReport` | |
| Scheduled delivery of stored reports | ⬜ the web API is there now; what is left is running as someone on a schedule | #50–#53, #66 |
| Mail merge templates | ⬜ `ravenrs-word` already keeps `MERGEFIELD` codes, and nothing fills them; editing the template in the app takes the `DocumentEditor` (#405) | #618 |
| Analytical panels people create, kept as records | 🟡 `AnalyticsModule`: tiles of numbers and charts, edited on generated forms. No canvas designer, and tile sizes are not kept | |
| Analytical panels declared in code | ✅ `AnalyticsPanel` with `AnalyticsApp::analytics_panel`: numbers, bars, lines, pies and doughnuts over a struct, with filter and date interval per tile, read under the person's permissions | |
| Numbers with a level, and restricted instead of zero | 🟡 `AnalyticsPanel::level(Thresholds::at_least / at_most / level_with)` shows in good standing, attention or critical with its tone; a tile whose reader may not read the entity or a field it uses says "Restricted to your role", in every panel, declared or kept. `group` with `group_note` and `group_view` makes one card under the worst level, restricted as a whole when nothing in it can be read; `number_with` works a number out in code from what it declares it reads; `document` and the panel's print button give the same reading on paper. A kept tile takes the same rule from `good_from`, `attention_from` and `higher_is_better` | #864 |
| Roles, policies and permissions on entities, records, fields, navigation and actions; several roles in any or in all | ✅ `Role`, `Permissions`, enforced in `SecuredObjectSpace`, also with no screen | |
| Policy changed while running, by administrators on generated screens | ✅ `security_entities`; losing a role takes effect at once | |
| Permissions that follow associations | 🟡 aggregated collections go with their owner; everything else asks for permission on both sides, as the documented manual mode does | |
| Signing in with passwords, lockout, password changes, other ways in | ✅ `SecuredApp`, `UserDirectory`, `Authenticator`. No OpenID Connect, LDAP or second factor built in: `Authenticator` and `IdentityProvider` are where they go | #615 |
| Password policy, lockout limits and sessions that end when idle | ✅ `SecuredApp::password_policy(rule)`, a function of the name and the password (also `UserDirectory::with_password_policy`) is asked about every new password, after its length: the first administrator, changing one's own, the forced change and one given by an administrator, and its words show on the form (`PasswordError::Refused`). `SecuredApp::lockout(attempts, minutes)` (`UserDirectory::with_lockout`) replaces 5 and 15. `UserDirectory::unlock(by, user)`, and Unlock user on the list of users, let someone waiting in with their password, for an administrator only, with a note on the audit trail and no password. `SecuredApp::idle_timeout(duration)` takes the session back to the door after that long with no key, click, pointer movement or scrolling, by the clock of the window | #382 |
| Access for a while with a reason and a deadline, and revoking a user | 🟡 `TemporaryAccessPolicy`, `SecurityContext::grant_temporary_access` and `revoke_user`, `UserDirectory::end_expired`, `expires_at` on the user and the `SecurityTemporaryAccess` record. `SecuredApp::temporary_access(policy)` turns off who expired before each sign in and, in an open session, at most every `check_every`, so its next screen reads nothing. On the list of users, Grant temporary access (reason and hours, the password shown once) and Revoke access (with a confirmation); the web API ends the session of a user expired or revoked on the next call | #857 |
| Audit trail: author, old and new values, modes, settings, collections, custom data | ✅ `AuditedObjectSpace`, `AuditSettings`, `AuditTrail::custom`. Only what goes through it is seen | |
| A list as a chart | 🟡 `Chart` editor: bars, lines, areas and pies, summed by argument, money in whole units. Not exported or printed with the list | |
| A list on a calendar, and on a timeline of resources | 🟡 `Calendar` shows a month, and `Scheduler` a row per resource where records move, resize and get created. No recurring events or day and week views of hours | #227, #568 |
| A list as a tree | 🟡 `Tree` editor over a reference to itself. Columns take the `TreeGrid` | #401 |
| A pivot grid over a list | ⬜ takes the `PivotGrid` | #403 |
| State machines: states, transitions, actions and appearance by state | 🟡 `StateMachine`, refused in the object space, with `locked` states in which a stored record changes in nothing but its state. Declared in code; defining them at run time is not there | #616 |
| Sealed records changed only by a justified amendment, in the same commit and audited | 🟡 `Seal`, `Amendment` (correction and closing), refused in every object space. The generated action (`<Amendment>.Amend`) opens the amendment pointing to the record. `SqlBuilder::sealed_guards` makes SQLite and PostgreSQL refuse a sealed record written directly | #856 |
| Period closing: approved versions with the document's hash, frozen records, justified reopening | ✅ `PeriodClosing`, `approve`, `reopen` and `archived_document`, refused in every object space, `requires_none` included, with the period row locked in PostgreSQL and MySQL. Documents go to any `AttachmentStore`, `PostgresAttachmentStore` (`BYTEA`) among them. `ClosingModule` gives the actions and the screen of the versions | #855 |
| Reminders of records: come up when due, put off, dismiss | 🟡 `Reminder`, for the application only: no channels outside it, and a change made by someone else shows on the next read | #617 |
| A summary of what is overdue and what falls due, by person and by permission | ✅ `DueDigest`, `digest_of`, `due_digest_for` and the preference per person in the `SettingsStore`. The session opens with a message per entity, with a button to its list (`App::due_digest_notice(false)` turns it off, `show_due_digests` shows it elsewhere). The button opens the list on the records of the notice, and the words come from the catalog. Each person chooses, beside the account, off or how many days before | #860 |
| PDF viewer for files, rich text and spreadsheet editors | ⬜ `DocumentViewer` shows the engine's documents, and does not read PDF files. The engines are there (`ravenrs-pdf`, `ravenrs-word`, `ravenrs-sheet`); the editors on top of them are not | #404, #405 |
| Replaceable list editors | ✅ `register_list_editor`, picked by `EditorType` or `DefaultListEditor` in the model | |
| Filters in the model, a list's own criteria, filtered link window, functions of the application | ✅ `ListFilter`, `list_criteria`, `lookup_filter` on a collection, `register_function` | |
| Migrations of a managed schema, entities from an existing database, model differences in a database | ✅ `migration`, added columns, `entities_from_schema`, `SqliteModelStore` | |
| Translated captions and options, rules in the model | ✅ `translation`, `set_language`, `Rules` under an entity | |
| Records no storage keeps, services, initial records | ✅ `transient`, `ListView::source`, `service`, `Module::initial_records` | |
| Concurrent changes | 🟡 `merge_changes`: different fields both stand, the same field asks, showing both values. `FieldInfo::row_version` gives each record a version that storage starts at 1 and adds one to on each keeping; keeping a record someone else kept after it was read, or deleting it as it was read (`ObjectSpace::delete_read`), is refused with `SpaceError::Outdated`, in memory, SQLite, PostgreSQL, PostgREST and through the server. The form then offers to reload, and to keep one's own only to whom may write the record as it is kept now. An owner with a version and `aggregated` collections moves on whenever a part of it changes, so a result worked out over an old picture of the whole is refused with `Outdated` of the owner (`revised_owners`) | #241, #1073, #1074 |
| Custom fields in the model, stored or calculated | ✅ `$new` under `Members`, `App::administrator_settings`, `App::storage_for`; plain values only | |
| Keys: number, text, GUID | ✅ `FieldKind::Guid` | |
| More editors: criteria, tags, predefined values, masks, progress, display formats, titled groups | ✅ `criteria_of`, `FieldKind::Tags`, `predefined`, `edit_mask`, `Progress`, `display_format`, `group`. A Rust struct does not expand into a group by itself | |
| Records no storage keeps with references, by key, with collections, from the navigation | ✅ `use_records`, `use_collection`, `ObjectKey` | |
| Dashboards switched by variants | ✅ `DashboardInfo::variant` | |
| Translating captions outside the code | ✅ `export_captions`, `import_captions`, as CSV | |
| Numbers above a generated list, and an empty list by role | ✅ `EntityInfo::indicator(ListIndicator::new(caption, series).filter(..).note(..))` draws a `Stat` per number above the list, side by side, or one under the other below 720 of width, over every record the person may read; one whose entity or field they may not read says "Restricted to your role", never zero. `EntityInfo::empty_hint` gives whom may create an `EmptyState` with the next step and the New button; whom may only read is told records show up once someone allowed adds them. `EnumOption::tint` shows a value as a badge of its tone, and `FieldInfo::badge` a field that is not an enumeration as a badge in the tone its appearance rule gives the record (the model says it with `Columns/<field>/Display = "Badge"`). `FieldInfo::list_detail` puts another field under it in the cell (`Columns/<field>/Detail`), exported on one line with " · ", hidden from whoever cannot read it. `ActionCategory::InRow` puts an action on each row. The derive takes `empty_hint`, `badge`, `list_detail` and `tint` on the options of an enumeration | #865 |
| Ready-made records | ✅ `ravenrs-app-library`: person, organization, address, country, task, event, note and file | |
| Bills to pay and to receive with the cash book | ✅ `ravenrs_app_library::finance`: categories, cash book, bills and settlements; `settle` with interest, fine and discount, in part or in full, `reverse` by an entry of the opposite sign, `split` and `plan` to the cent, `cancel`, `position`, `statement`, `annual`, `forecast` and `category_guard`, and the actions Settle, Split and Reverse (`FinanceActions`, each needing `Write`). The reports print as documents (`statement_document`, `annual_document`, `position_document`, `forecast_document`). Settle opens a window to review the date, interest, fine and discount before it settles (`settle_review`), and Split one to review the installments and the first due date (`installment_plan`). `audit` asks the trail for settlements and entries in full, and the bills have the summary of what falls due (`DueDigest`). Behind the feature `finance`, on by default | #859 |
| Clone object | ✅ `CloneModule`: only what says it can be, with `non_cloneable` and `aggregated` | |
| File attachments | ✅ `AttachmentStore`, out of the record, with a button to save the file | |
| Deleted records kept in a recycle bin, restored or purged | ⬜ `delete` removes the record; the audit trail keeps what it held, and nothing brings it back | #613 |
| Search across every entity, with a text index and permissions on the result | ⬜ each list searches its own text fields with `Contains`; no index in any adapter | #614 |
| Notifications by criteria: in the app, by e-mail and by webhook | ⬜ the outbox and `Dispatcher` are there to carry them; no rule or channel yet | #617 |
| Importing records from CSV and XLSX through the model | ⬜ | #228 |
| Web API: protected CRUD, filters, pages, deep updates, batches, own endpoints, OpenAPI | ✅ `ravenrs-app-server`, on a contract of its own rather than OData | F12 |
| PostgreSQL | ✅ `ravenrs-app-postgres`, over what SQL databases share in `ravenrs-app-sql`; schema reading, model and attachment storage only in SQLite for now | F12 |
| Hosted PostgreSQL (Supabase, Neon, Nhost) by address | 🟡 `PostgresBackend::connect`: TLS that checks the certificate, poolers in transaction mode, a connection that dropped opened again. Tested against PostgreSQL 17 and PgBouncer 1.26 in containers, and against Neon (direct, `-pooler`, after a suspension) and Supabase (direct and session, without TLS). Supabase with its own authority and Supavisor on 6543, and Nhost, not yet | #325 |
| PostgreSQL through PostgREST (your own, Supabase, Neon's Data API) | 🟡 `ravenrs-app-postgrest`: filters on the server, a commit in one transaction as the person signed in, so row level security holds. Desktop only; tested against PostgREST in containers, Neon's Data API (all, with the contract) and Supabase (all but a filter its firewall refuses, #388) | #330 |
| PostgreSQL over GraphQL (Hasura, Nhost) | ⬜ | #335 |
| A GraphQL API generated from the model, with the permissions of the web API | ⬜ the web API with OpenAPI stays the main contract | #619 |
| Remote object space, so the web has real storage | ✅ `ravenrs-app-remote`: a copy in memory of what the person can see, written back in batches | F12 |
| API keys for other systems; settings kept by scope | ✅ `/api/auth/keys`, `SettingsStore` and `/api/settings/{name}`; the theme someone chose comes back | F12 |
| Scheduled tasks that run once across processes, and a worker in a process of its own | ⬜ work in the background and events in the same commit are above; what runs on a schedule is not | #66 |
| Multi-tenancy | 🟡 events, webhooks and the test kit keep an organization; a tenant moves between SQLite and PostgreSQL from its stamped backup, checked table by table (`TenantImport`); resolving the tenant and a database per tenant are not there | #225, #243 |
| AI: natural language filters, writing help, smart paste | ⬜ local by default; a paid provider with the person's own key, account or cloud credentials only by an explicit choice | #28, #549 |
| A command-line tool that creates projects step by step from templates; deployment and diagnostics guides | ⬜ | F15 |
| An installer with Zed as the editor for projects, its extension and skills, and a graphical viewer of a project | ⬜ | F16 |
| Modules that declare version, targets, databases, permissions, migrations, jobs and providers, and turn off without losing data | 🟡 `ModuleManifest`, checked by `ApplicationBuilder::build`; `switch_off` and `Application::guard`. The generated screens do not use the guard yet (#242); not listed by the CLI or MCP yet (#81) | #271 |
| Failures that say a capability is missing, a failure is temporary or the outcome is unknown | ✅ `SpaceError::Unavailable`, `Temporary`, `Unknown`, with `is_temporary` and `may_have_happened`; SQLite busy is temporary, and a commit PostgreSQL did not answer is unknown | #270, #1402 |
| Providers that declare what they can do, and a contract to send events | 🟡 `Provider`, `EventSink`, `CAN_TELL_STATUS`. A send has a deadline in the record (`Dispatcher::lease`), but nothing cancels a send in progress | #270, #255 |
| Events written in the same commit as the change that raised them | ✅ `ObjectSpaceExt::emit`, `Event`, `OutboxModule`: one event per organization and key, kept with the change or not at all; `Dispatcher` sends them in this process | #254 |
| Delivering events with limited retries, reconciling before sending again | 🟡 `Dispatcher`: `sending` kept before each send with a deadline, backoff by the clock, reconciling with `status` before sending again, `run_as` that reads the worker's permissions again on every run, and the `Reprocess` action under the same key. Runs in this process, called by the application; no scheduler or worker process yet (#66, #226), and the events show in the generated list of `OutboxEvent`, with no screen of their own | #255 |
| Incoming webhooks, signed and deduplicated per organization | ✅ `ApiService::webhook` with `Webhook`: `POST /api/hooks/{source}` checks the organization header and the HMAC-SHA256 of the body before reading it, keeps each event in `WebhookEvent` by organization, source and provider id, applies it once and never lets an older fact of the same subject undo a newer one; the effect and the record go in one commit. No providers of their own and no screen to register webhooks yet | #256 |
| Signing in through an external identity provider, linked by issuer, with sessions that can be revoked | 🟡 `ExternalSignIn` over an `IdentityProvider`, `UserDirectory::link_external` and `unlink_external` by issuer and subject, `SecurityContext::signed_in_with`; roles always from the local user, `AuthError::Unavailable` when the provider is out of reach. No OIDC provider or MFA built in yet, and no screen to link | #257 |
| Durable processes: a task inbox, delegation, deadlines and resuming after a restart | 🟡 `ravenrs-app-requests`: a task per request and step with its role and deadline, the generated list of open tasks as each role's inbox (`task_reader`), rules as expressions (`Step::when`), delegations that end (`delegate`, `delegated_roles`), resuming from storage. Escalating overdue tasks waits for #66 | #258 |
| Conversations kept with members, delivery state and unread counts | 🟡 `Chat` draws a conversation; nothing keeps one | #259 |
| Forms published in versions, and audiences by criteria | ⬜ | #260 |
| Issued documents frozen at a template revision, with a hash and a checked download | 🟡 `AttachmentStore` keeps files by key; reading a key checks no permission | #261 |
| Charges, receipts and refunds through one provider contract | ⬜ | #262 |
| Passes checked by the service, with separate states for reading and printing | 🟡 `ravenrs-graphics` draws the code (`barcode::encode`) and reports print it as `ControlKind::Barcode`; nothing reads one or knows if it printed | #263 |
| Pages with draft, version and audience, in an optional package | ⬜ | #264 |
| A media player that says what each host can play | 🟡 `SoundClip` and `AudioPlayerButton` play sound; no video | #265 |
| An MCP server of the application, acting with the person's permissions and asking before writing | ⬜ `ravenrs-mcp` answers about the framework only | #266 |
| A test kit for reusable modules: two organizations with the same keys, units, people, example roles, a controlled clock | ✅ `ravenrs-app-testkit` | #268 |
| Requests decided step by step, with steps, roles and rules from the application, idempotent decisions and an event in the same commit | 🟡 `ravenrs-app-requests`, in two applications of `examples/contracts`. Tasks, inboxes, deadlines and delegations since #258 | #268 |
| Finding the contracts of reusable modules: scenarios and groups with their owners, the state of each capability | ✅ `app_contracts` and `parity_status` with `document: application` in `ravenrs-mcp`; the skill that `cargo ravenrs` installs points to them | #274 |

## What each storage adapter guarantees

Every adapter of `ObjectSpace` runs the same battery, `ravenrs_app_testkit::contract::run`: values of every kind, filters, order, pages, calculated fields, all or nothing, conflicts, states, rules, the audit trail in the same commit and permissions. Where adapters differ, each declares what it does in `Capabilities`, and the battery checks it does that, never that it passed. A test of `ravenrs-app-testkit` checks this table against them.

| Adapter | Two programs creating records at once | An update over another program's |
|---|---|---|
| `MemoryDatabase` | different keys | conflict |
| `ravenrs-app-sqlite` | the second commit fails | conflict |
| `ravenrs-app-postgres` | the second commit fails | conflict |
| `ravenrs-app-postgrest` | the second commit fails | conflict |

"The second commit fails" means both took the same next key, and the second commit is refused whole: one program at a time should create records there. "Conflict" holds for entities with a `FieldInfo::row_version`: the update, or the delete of a record as it was read (`ObjectSpace::delete_read`), is refused with `SpaceError::Outdated`, and nothing of its commit is kept; without one, the last commit wins. `ObjectSpace::delete`, by the key alone, deletes whatever is there (#1073).
