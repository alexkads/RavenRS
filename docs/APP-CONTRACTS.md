# Contracts and acceptance scenarios for reusable modules

What a reusable component, module or plugin of `ravenrs-app` has to honor so that **any** application can install it, and the scenarios that prove it. The state of each capability lives in [APP-PARITY.md](APP-PARITY.md); this page says what “done” means. Coordination: [issue #253](https://github.com/alexkads/RavenRS/issues/253).

**Status: specification.** Nothing on this page is implemented by this page. Names in `code` that do not exist yet are illustrative; each implementation issue decides the final ones.

## Rules every package follows

- Public APIs, schemas, events and base examples use generic words: organization, unit, person, group, session, request, obligation, posting, document, resource.
- No generic package requires a concept of one sector. Sector presets live in optional packages, named as such.
- The application supplies eligibility, access, calendar, approval, billing and retention rules through documented contracts. A missing setting never grants wide access.
- A package never reads another application's private tables and never depends on its binary. It integrates through public APIs and the authorized context.
- At least two consumers from different sectors exercise the same package with different settings, without copying it. Changing one consumer never needs `if application == "..."` in the framework.

## Test fixture

Every scenario runs on synthetic data, with no private database, credential or account. [`ravenrs-app-testkit`](../crates/ravenrs-app-testkit) builds it: organizations, units, people, the example roles and a controlled clock.

| Record | Fields and relations |
|---|---|
| `Organization` | id, name. T1 and T2, isolated |
| `Unit` | id, organization, name. U1 and U2 in T1; U1 in T2 |
| `Person` | id, unit, name, contact, reserved note. A P1 in T1 and another P1 in T2 |
| `Membership` | person, group, start and end |
| `Group`, `Session` | unit, owners, eligible participants, start, end, time zone, state |
| `Request`, `Decision` | requester, kind, state, approver, deadline, reason, version |
| `Obligation`, `Posting` | amount in minor units, currency, state, source reference, uniqueness of the effect |
| `Document`, `Revision` | owner, audience, version, content hash, issue and signature state |
| `Resource`, `Reservation` | unit, availability, interval, preparation time, link to the request |

### Profiles of the example policy

The policy belongs to the test application, not to RavenRS. Composition and precedence of roles are documented and tested; nothing is inferred from a role's name or from a hidden menu.

| Profile | Granted | Refusal to prove |
|---|---|---|
| Administrator of T1 | administration of T1 | never enters T2, never becomes a global operator |
| Registrar of U1 | people and common data of U1 | no finance, reserved notes or people of U2 |
| Finance of U1 | obligations and postings of U1 | no reserved notes, no finance of U2 |
| Owner of G1 | sessions and attendance of G1 | cannot write to G2 by changing keys or references |
| Participant P1 | own profile, requests and what is shared | cannot reach the P1 of T2 or another person of T1 by id |
| Integration worker | only the operation and organization granted to the job | no universal administrative account |
| Revoked user | nothing new | sessions, files, subscriptions and MCP tools keep no earlier access |

### Conventions

- T1 and T2 use the **same local keys** on purpose, to catch mixing across connection, cache, file, job and event.
- Money is an integer in minor units: `10000` is 100 units when the currency scale is two. The application declares currency and scale; no contract fixes one currency.
- Times keep the instant and the time zone the rule needs. Tests use a controlled clock, never the machine's clock or language.
- Identity and organization come from a trusted source. An `organization_id`, author or role sent by the client grants nothing.
- A critical write is atomic within its documented boundary. External effects go through events and idempotency keys; a network failure does not mean the operation did not happen.

## Contract 1: module and host application

**Input:** module settings, an authorized data context, the access policy, language, clock and the providers the module needs.
**Registers:** entities and adapters, actions, screens, migrations, jobs, translations and capabilities.
**Output:** public surfaces the application can use, and clear configuration and compatibility errors.

`Module` (`crates/ravenrs-app/src/module.rs`) declares its name, dependencies, entities, view and window controllers, model extensions, its model difference and initial records. `Module::manifest` adds a `ModuleManifest`: its version, the range it accepts of each module it depends on, targets, databases, capabilities the host has to offer, and the roles, migrations and jobs it brings. A module that says nothing is accepted everywhere.

`ApplicationBuilder` tells the target, the database and the capabilities of the host, and `build` refuses, naming the module: a dependency missing or outside its range, a cycle, an entity declared twice, a target or database not supported, a capability the host lacks, the same migration or job in two modules. `Application::manifests` lists what each module says.

`ApplicationBuilder::switch_off` turns a module off without deleting data and without granting access: its entities stay, read only, so they can be read and exported; its controllers and actions go; `Application::guard` refuses to write them with `SpaceError::Unavailable`.

A small application installs one module without the whole platform. A mobile client uses the service contract and never reads the server's SQLite directly.

## Contract 2: external provider

A provider declares the capabilities it supports, its settings and secrets, the authorized context it runs in, cancellation and timeout, its result and how to resume. A deterministic **fake provider** tests success, refusal, late answer, duplicate and outage with no paid account and no network.

In `ravenrs-app`, `Provider` names a provider and the capabilities it declares, and `EventSink` sends events under a key and, with `CAN_TELL_STATUS`, tells whether it already has one. Failures use the meanings of contract 3. `ravenrs_app_testkit::FakeSink` is the fake one.

A provider that pushes notifications in reaches `ravenrs-app-server` at `POST /api/hooks/{source}` (`ApiService::webhook`, #256). The service answers for one organization, with its own database; each source has a secret per organization, given to `Webhook::secret` and never written to a record, an answer, a log or a debug print. Before the body is read, the `X-RavenRS-Organization` header has to name an organization with a secret for that source and `X-RavenRS-Signature` has to be `sha256=` and the HMAC-SHA256 of the body with that secret; anything else gets the same 401, with no detail of which part failed. The body is `{ "id", "subject", "at", "data" }`, `at` in milliseconds at the provider. Each event is kept in `WebhookEvent` (`webhook_event_entity`) by organization, source and `id`: the same `id` again answers `duplicate` with no effect, and an `at` no newer than the last applied for the same `subject` is kept with `applied: false`. The handler runs with no person behind it, in a unit of work committed together with the record of the event.

Capabilities are honest: messaging may send without receiving, a printer may produce a document without confirming paper, storage may limit sizes, a player may not play every format on every host. The interface shows the effective capability and never shows a failure as success.

## Contract 3: commands, events and failures

Every operation that changes data documents its preconditions, permission, transaction boundary, idempotency, consequence, audit and the result shown to the person. An effect key belongs to its organization: a key of T1 never deduplicates an operation of T2.

In `ravenrs-app`, `ObjectSpaceExt::emit` adds an `Event` to the unit of work in progress, so the commit keeps the change and its event together or neither; an organization keeps one event per key. `OutboxModule` declares the entity, and `Dispatcher` hands pending events to an `EventSink` in this process.

The result distinguishes six meanings, all of them in `SpaceError` (`crates/ravenrs-app/src/space.rs`). `is_temporary()` says when trying again later may work, and `may_have_happened()` when doing it again could do it twice:

| Meaning | Today |
|---|---|
| Not allowed | `SpaceError::Denied` |
| Invalid data | `SpaceError::Refused`, `BadQuery`, `DuplicateKey` |
| Version conflict | `SpaceError::Conflict` |
| Capability unavailable | `SpaceError::Unavailable` |
| Temporary integration failure | `SpaceError::Temporary`; SQLite busy or locked by another connection answers it |
| Outcome still unknown | `SpaceError::Unknown`; a commit that lost the connection before its answer gives it, straight to PostgreSQL or through PostgREST |

Messages never reveal that data the person cannot reach exists.

### Sealed records and amendments

A sealed entity (`EntityInfo::sealed(Seal::when("[status] = 'closed'"))`) says, by an expression over the record **as stored**, when a record is closed. A closed record is not changed or deleted directly: the commit refuses it with `SpaceError::Refused`, naming the entity that amends it. The only way in is an amendment, a record of another entity declared with `EntityInfo::amends`:

- `Amendment::correction(target, reference)` corrects a closed target, which stays closed. A correction of an open target is refused ("correct it on its own form").
- `Amendment::closing(target, reference)` closes, ends or transfers an open target, which has to be closed after it. A target has one closing at most: a second is refused because the target is closed already.
- `.copies([..])` writes fields of the same name on the target, `.marks(field)` sets a yes-or-no field there, `.reason(field, n)` asks for a reason of at least `n` characters, `.before(field)` keeps, as JSON, the target's values that change, and `.apply(|amendment, target, space| ..)` does the rest in the same unit of work, such as creating the record a transfer goes to.

The amendment is written on its target as it is inserted (`apply_amendment`, called by every space here: memory, SQL and PostgREST), so whatever wraps the space sees the change to the target: `AuditedObjectSpace` keeps both, the amendment and the target's old and new values, in the same commit. If `apply` fails, nothing it did waits. The commit checks it all with `check_amendments`, reading what storage has inside the transaction: an amendment that is kept is never changed or deleted.

Permissions: creating an amendment needs `Create` on the amendment entity and `Read` on the target, not `Write` on the target. An `object_permission` that denies `Write` on closed records still holds for direct edits.

In SQLite and PostgreSQL the database itself can refuse a sealed record written by other ways than the framework: `SqlBuilder::sealed_guards()`, called after the entities, writes once, as a migration, a trigger on each sealed table that refuses an update or a delete of a row whose stored values meet the seal. The commit of an amendment writes down, in its own transaction, the records it changes (in `raven_amending`), so the triggers let only those through, and takes them away before it ends. SQLite refuses with `RAISE(ABORT, ...)`, PostgreSQL with `ERRCODE '23514'`. A database with no way to say it holds only to the rules of the framework.

Each amendment gets an action on its target, by itself: `<Amendment>.Amend`, with the caption of the amendment entity, as "Correct the lesson". It is on for one record that can take it (sealed, for a correction; not sealed yet, for a closing), and only whoever can create the amendment sees it (`Action::requires_on`). It opens a new amendment on its form already pointing to the record (`ActionContext::open_new`), for the reason and the new values; saving it is what applies it.

### Period closing

A period entity, such as a month, a term or a payroll, declares with `EntityInfo::period_closing` how it is approved:

```rust
EntityInfo::new("Term").period_closing(
    PeriodClosing::new("TermClosing")                  // the entity of the versions
        .freezes("Lesson", "[term_id]")                // a record and the reference to the period
        .freezes("Presence", "[lesson_id.term_id]")    // the path may go through other records
        .requires_none("Lesson", "[status] = 'draft'") // nothing of this to approve
        .reopen_reason(10),                            // characters a reason to reopen needs
)
```

`PeriodClosing::versions_entity` makes the entity of the versions: `period`, `version`, `approved_at`, `approved_by`, `digest` (sha256 in hexadecimal), `document` (the key in an `AttachmentStore`), `status` (`current` or `reopened`) and `reopen_reason`. Its key is the period's key and the version, as `7/2`, so two versions with the same number cannot be kept, and the commit finds the last one by key, without a query. `MemoryDatabase` adds it alone; a SQL database takes it with `managed`, like any entity.

- `approve(space, files, period, key, document, approver)` refuses while a record meets a `requires_none`, keeps the document, and writes the next version, current, with the hash, in one commit. If the commit fails, the document is removed; if it gets no answer (`SpaceError::Unknown`), the document stays, because the version may have been kept.
- `reopen(space, period, key, reason)` turns the current version into reopened, with the reason.
- `archived_document(space, files, versions, key)` reads the version through the space, so a `SecuredObjectSpace` denies it to whom cannot read, and gives the document only if it matches the hash; otherwise `ClosingError::Tampered`.

The commit checks it all with `check_closing`, in every space here (memory, SQL and PostgREST), reading what storage has inside the transaction: a record of a period whose last version is current is not added, changed or deleted, by its new values or by those stored; a new version comes next in sequence, current, with its hash and document, while the period has none current; a version kept changes only from current to reopened, with the reason, and is never deleted. `check_closing_model` refuses, when the model is made, a path that does not lead to the period by references.

`check_closing` also reads, with the `StoredList` each space gives it, what keeps the period open: a new version is refused while a record of the period meets a `requires_none`, as storage has it inside the transaction or as the same commit leaves it. `approve` asks first, so a refusal keeps no document. Before deciding about a period, the commit reads its row; in PostgreSQL and MySQL that read is `FOR UPDATE`, so approving a term and writing one of its lessons at the same time wait for each other. In PostgreSQL the documents go to `PostgresAttachmentStore`, as `BYTEA` in a table apart from the records.

`ClosingModule` (in `ravenrs-app-report`) gives the period its actions: Approve closing renders the document, keeps it as PDF and writes the version; Reopen closing asks for the reason; Archived versions lists each version (current, reopened, replaced) with its short hash and opens the document through the space, checked against the hash. Approving and reopening need `Write` on the period, and `action_ids` names them for an `action_permission`:

```rust
let module = ClosingModule::new("Term", files, |space, term| Ok(term_document(space, term)))
    .approver(move || who_is_signed_in())
    .words(ReportWords::pt_br());
let sales = Role::new("Sales").action_permission(module.action_ids()[0].clone(), Access::Deny);
```

### Access for a while and revoking a user

An administrator gives someone, such as support, access with a reason and a deadline:

```rust
let policy = TemporaryAccessPolicy::new("Support") // the role the user gets, not administrative
    .max_hours(72)                                  // the longest it lasts
    .min_reason(10)                                 // characters the reason needs
    .name_prefix("support-");                       // how the user is named
let access = context.grant_temporary_access(&policy, "cash register support", 2)?;
// access.user_name, access.password (shown once, never kept or audited), access.expires_at
```

In one commit, written to the audit trail when the context has one, it creates the user with `expires_at`, links the role and keeps a `SecurityTemporaryAccess` with the reason, who granted it, when and until when. The password is random, from the same source as the salt of the hash, and `TemporaryAccess` does not show it in `Debug`.

- Past `expires_at` the user is not active: `authenticate` turns them off first (`UserDirectory::end_expired`) and refuses with the same `AuthError::Rejected` as a wrong password, and `identity_by_key` gives nobody, so the next `reload` of an open session leaves it no permission. The access ends with `ACCESS_EXPIRED`.
- `revoke_user(&key)` turns the user off, with their API keys, and ends their open accesses with "Revoked by <name>", in one commit. Nobody revokes themselves (`AccessError::OwnUser`), nor the last active administrator (`AccessError::LastAdministrator`).
- Only an administrator does either (`AccessError::NotAllowed`). An access that ended is sealed: it does not change again.
- `TemporaryAccessPolicy::clock` reads the time from elsewhere, so a test moves past the deadline without waiting.

`SecuredApp::temporary_access(policy)` checks, when it is built, that the role is there and not administrative; it ends who expired before each sign in and, at most every `check_every` by the policy's clock, when a screen of an open session opens.

With a policy, the list of users has Grant temporary access, which asks the reason and the hours and shows the user, the deadline and the password once, and Revoke access, which asks first.

The web API reads who a session is on each call, so a user expired or revoked gets 401 on the next one.

### Due dates summed up for each person

An entity with a due date declares how it is summed up, apart from `Reminder`, whose field is put off and dismissed: a `DueDigest` never writes to its field.

```rust
EntityInfo::new("Invoice").due_digest(
    DueDigest::new("due_on")            // a Date or DateTime field
        .pending("[status] = 'open'")   // only what is still pending
        .label("description")           // what names a record; the default property otherwise
        .amount("amount")               // a Money field, added up for whom reads it
        .words("conta", "contas")       // the word for one and for several
        .named(3)                       // how many it names; the rest it counts
        .hidden_amounts("Os valores ficam com a Tesouraria."),
)
```

- `digest_of(entity, records, today, advance_days, show_amounts, words)` is the plain calculation: overdue is before `today`, coming is up to `advance_days` after it, in due order, naming `named` and "more N". Without `show_amounts` no amount is in the text, and the `hidden_amounts` sentence goes in its place. A record whose amount came empty, as a record permission leaves it, takes the total out instead of adding nothing. `DigestWords::portuguese()` and `english()` give the words around the entity's own and how money is written.
- `due_digest_for(space, entity, permissions, today, preference, words)` gives nothing to whom cannot read the entity or turned it off, reads through their space (only records they read), and shows amounts only if `permissions.can_field(Read, entity, amount, None)`.
- `digest_preference` and `set_digest_preference` keep `{ enabled, advance_days }` under `due-digest/<Entity>` for the person (`SettingScope::User`): on, three days ahead, by default; 0, 1, 3 or 7 days; nobody keeps someone else's.

On opening, a session shows a message per entity with a `DueDigest`, by the person's preference and permissions, with a button that opens its list; `App::due_digest_notice(false)` turns it off, and `show_due_digests(session)` shows it where an application wants.

The button of the notice opens the list on the records it is about (`Session::open_view_filtered`, by their keys); opening the list another way shows it all. The words come from the catalog (`DigestWords::from_texts`, keys `ui.due_*` and the money of `format.*`).

Beside the account, a bell opens "Due date notices": each entity with a `DueDigest` and the choice of off, on the day, or one, three or seven days before, kept by `set_digest_preference` for that person only. It shows when someone is signed in and the application keeps settings.

### Bills, settlements and installments

`ravenrs_app_library::finance` brings the entities (`finance_category`, `ledger_entry`, `commitment`, `settlement`, or `LibraryModule::finance()`) and services over `&mut dyn ObjectSpace` that write all they do in one unit of work and commit it, or roll it back:

- `settle(space, bill, SettleInput::new(on, principal).interest(..).fine(..).discount(..), today)` writes the settlement, the cash book entry of the total and the bill as `partial` or `paid`. A date after `today`, an amount below zero, a discount that leaves nothing and more than what is open are refused, and nothing is written.
- `reverse(space, settlement, reason, today)` needs a reason; it writes an entry of the opposite sign that points to the first, marks the settlement reversed and gives the bill back what it settled. Nothing is deleted.
- `split(space, bill, n, first_due)` and `plan(amount, n, first_due)` divide with `allocate`, the rest in the last, on the same day of the following months or the last day of a shorter one; the bill becomes `split`. `cancel` on it cancels only the installments still open.

The rules hold wherever records are kept: the status moves only by the declared ways, each while `settled` agrees with it; `paid`, `cancelled` and `split` are `StateMachine::locked`, so nothing but the status changes, and `settled` only together with it (`unlocked_with`); an entry written by a settlement and a reversed settlement are sealed.

`position(space, today)` gives what is open to pay and to receive and how much of each is overdue; `statement(space, from, to)` gives the cash book with the balance before, each line with its balance, and the balance at the end; both read as the space shows the records.

`annual(space, year)` gives the twelve months with what came in, went out and the balance by category; `forecast(space, month, today)` gives the open bills due in the month, what is left of them and how many are overdue.

`category_guard(stored)` is a watcher for each unit of work: a bill or an entry with a category of the other kind is refused, and so are deleting a category in use and changing it to a kind its movements do not have.

`LibraryModule::finance()` brings `FinanceActions`: Settle (what is left, today), Split (in the installments typed) and Reverse (with the reason typed), each with its id and needing `Write`, enabled only on the records they fit.

Settle opens a window to review the settlement (`settle_review`, an entity no storage keeps), filled with today and what is open; the person changes the date, interest, fine and discount, sees the total that goes to the cash book, and OK settles what it says.

The reports print as documents, in `ravenrs-app-report`: `statement_document`, `annual_document`, `position_document` and `forecast_document` take what the services read through the person's space and write money and dates in a `Culture`, with the heads of the columns from the catalog (`report.finance_*`). Each gives a `Document` to show, print or keep as PDF.

The tests run in memory, in SQLite and, with `RAVENRS_POSTGRES_URL`, in PostgreSQL.

## Scenarios

Each scenario has one owner issue, where its checklist lives. The text of the interface may change; the observable result is the contract. Sketches V01–V16 and diagrams D01–D03 are in the [visual appendix of #253](https://github.com/alexkads/RavenRS/issues/253#issuecomment-6828194062).

| Scenario | What it proves | Owner |
|---|---|---|
| C01 | The same read through the local and the remote client returns the same allowed fields; a forged key of T2 is refused; paging and export keep the scope | #226 |
| C02 | A relation is authorized on create too, including references the storage computes; switching organization clears the previous context | #232, #225 |
| C03 | An external identity never widens scope: no linking by e-mail, revocation stops the next operation, provider outage has a documented recovery | #257 (done) |
| C04 | A second writer on the same version does not overwrite silently (`FieldInfo::row_version`, `SpaceError::Outdated`, done in #241); a backup of T1 restores on a clean install, a file of T2 is refused; migrations keep data and can be recovered | #241, #229, #243 |
| C05 | An offline change reconciles once; a permission revoked meanwhile is refused; an online-only command shows pending, never false success; turning a module off keeps reads and exports | #240, #242 |
| C06 | An approval survives a restart without losing or repeating a decision; self-approval follows the application's policy; delegation ends on its date | #258 (done) |
| C07 | An event leaves only after its commit; a duplicate or a crash between send and confirmation never doubles the effect; an unauthenticated incoming event is refused | #254 (done), #255 (done in this process), #256 (done) |
| C08 | Conversations follow membership and the application's history policy; a repeated notification does not duplicate a message | #259 |
| C09 | A published form keeps its versions; an audience fires once per change; a field without read permission never leaks through filter, preview or count | #260 |
| C10 | An issued document stays frozen at its template revision, with its hash; download checks permission; a repeated signature callback changes nothing | #261 |
| C11 | Two requests for the last resource confirm one; one occurrence moves without the series; a staffing suggestion stays a proposal | #227 |
| C12 | A payment confirms the right obligation once; a partial refund keeps the original; a callback for the wrong organization is refused | #262 |
| C13 | A pass is validated by the service, not the scanner; reading it twice does not add attendance; printing and attendance have separate states | #263 |
| C14 | Map, list and report show the same allowed people; nothing of U2 appears anywhere; a failed geocoder keeps the address | #170 |
| C15 | A page has draft, version and audience; a direct address checks the audience; publishing installs without the other modules | #264 |
| C16 | Preview and public output stay apart; a disconnected screen recovers; the player states what each host can play | #237, #265 |
| C17 | Card, chart, list and export share filter and period; restricted is not zero; aggregation happens in storage; one failing tile does not break the rest | #203 |
| C18 | An assistant sees and changes only what its user can; a write shows its effect first and is checked again on confirmation | #266 |
| C19 | One package runs in two applications of different sectors, with different entities, texts, roles and policies, without copying it | #268 |

## First slice

[`ravenrs-app-requests`](../crates/ravenrs-app-requests) is the first package held to these contracts (#268). Its tests prove, on the fixture:

- **C02**, as far as `master` goes: a registrar of U1 reads only the people of U1, never the reserved note, and cannot create a person in U2; T1 and T2 never mix although they share keys; a worker reaches only the entities of its job. References computed on create wait for #232.
- **C06:** the role of each step and the application's own rule decide; a decision on an old version is a conflict; reopening the SQLite files continues on the right step, and the same decision sent again changes nothing.
- **C07, minimum:** a refused decision leaves no event; an answer lost on the way back is checked before sending again; a destination that stays down ends in failed after the limit; the same local key in T1 and T2 makes two effects.
- **C07, delivery** (`crates/ravenrs-app-testkit/tests/delivery.rs`, #255): a worker that stops after the send leaves the event `sending`, held until its deadline and then reconciled with the destination, with no second send; one that stops before the destination kept it sends once more; a destination that stays down is tried by the clock, 30 s and then 60 s later, and fails, seen only by those granted the events; a worker turned off is refused on its next run; sending again takes permission to write events and keeps the key, and the destination keeps one effect.
- **C07, incoming** (`crates/ravenrs-app-server/tests/hooks.rs`, #256): a missing, wrong or tampered signature is refused with the same words and no effect; an event signed for T2 at the address of T1 is refused and leaves the same key of T1 untouched; the same event twice has one effect; an older event after a newer one is kept and leaves the newer state; the secret is in no record, answer or debug print; over real HTTP a signed notification needs no token while the rest of the API still does.
- **C19:** [`examples/contracts`](../examples/contracts) installs it in two applications outside this workspace.

## Groups

What each group of capabilities uses today and where the rest is followed. *Master* means it is in `master` and not yet in a published release; the last published release is 27.1.27. Targets: `ravenrs-app` builds for desktop, web (wasm32) and server; `ravenrs-app-sqlite` and what stands on it are native only.

| Group | Package or API to use | Depends on | Targets and databases | State | Owner |
|---|---|---|---|---|---|
| M01 API and client | `ravenrs-app-server`, `ravenrs-app-remote`, `ravenrs-app-sql`, `ravenrs-app-postgres` | security of `ravenrs-app` | desktop, web, server; SQLite, PostgreSQL | in PR #244 | #226 |
| M02 Organization and unit | `SecuredObjectSpace`, `Role::object_permission`, `member_permission` | #225 for the organization in context | any; any | partial; references on create in PR #236 | #225, #232 |
| M03 Identity | `Authenticator`, `UserDirectory`, `SecurityContext`, `ExternalSignIn`, `IdentityProvider`, `Claims` | | any; any | partial (master): outside identities linked by issuer and revocable (#257); no OIDC provider or MFA | #257 |
| M04 Data and recovery | `merge_changes`, `FieldInfo::row_version`, `revised_owners`, `SpaceError::Outdated`, `SqliteBuilder::migration`, `SpaceError::Conflict`, `TenantExport`, `TenantImport` | | native, server; SQLite, PostgreSQL | partial: a version per record, checked on keeping and on deleting what was read, PostgREST included (#241, #1073), and the revision of an aggregate, moved on by any of its parts (#1074); moving a tenant between SQLite and PostgreSQL with `TenantImport` (#243); backup in PR #230 | #229 |
| M05 Offline and features | `ApplicationBuilder::switch_off`, `Application::guard` | #241 | any; any | partial (master) | #240, #242 |
| M06 Durable processes | `ravenrs-app-requests` (`RequestsModule`, `Step::when`, `Step::due_in`, `task_reader`, `delegate`, `delegated_roles`, `tasks_for`), `StateMachine` | #66 for escalation | any; any | partial (master): tasks, inboxes, deadlines and delegations done (#258); no escalation | #66 |
| M07 Events and worker | `ObjectSpaceExt::emit`, `Event`, `OutboxModule`, `Dispatcher`, `Provider`, `EventSink`, `CAN_TELL_STATUS` | #66 | any; any | partial (master): events in the commit (#254), delivery with tries, deadline and reconciling (#255) and signed incoming webhooks (#256) done, in this process only; no scheduler or worker process yet | #66 |
| M08 Conversations | `Chat`, `ChatMessage`, `AttachmentStrip` widgets | #254, #255 | desktop, web; — | partial: drawing only | #259 |
| M09 Forms and audiences | `FilterBuilder`, `ravenrs-criteria`, `EntityInfo` at run time | #232 | any; any | planned | #260 |
| M10 Documents | `AttachmentStore`, `SqliteAttachmentStore`, `ravenrs-report-pdf` | #256 | any; any | partial: files by key, no issued revisions | #261 |
| M11 Schedule and resources | `EventCalendar`, `Scheduler`, `RecurrenceRule`, `RecurrenceEditor` widgets | | desktop, web; any | partial; recurrence in PR #251 | #227 |
| M12 Payments | `EventSink` and `SpaceError` meanings as the base | #254, #256 | any; any | planned | #262 |
| M13 Passes and devices | `ravenrs_graphics::barcode::encode`, `ControlKind::Barcode` | #237 | desktop, web; any | partial: codes drawn and printed only | #263 |
| M14 Maps | none yet | #232 | desktop, web; any | planned | #170 |
| M15 Publishing | `RichText` | `ModuleManifest` | desktop, web; any | planned | #264 |
| M16 Media | `SoundClip`, `SoundProvider`, `AudioPlayerButton` | #237 | desktop, web; — | partial: sound only | #265, #237 |
| M17 Analysis | `AnalyticsModule`, `DashboardInfo`, `Chart` | #181 (PR #223) | desktop, web; any | partial | #203 |
| M18 Assistant | `ravenrs-mcp` (about the framework, no effects), `ravenrs-ai` (local models) | #257, #226 | desktop, server; any | planned for application data | #266 |
| M19 Package in two applications | `ravenrs-app-testkit`, `ravenrs-app-requests`, `ModuleManifest`, `examples/contracts` | | any; memory, SQLite | done (master, not published) | #268 |

## Running the scenarios

Everything below runs on synthetic data, with no account, credential or private database, from a clone of the repository:

```bash
cargo test --manifest-path camadas/app/Cargo.toml -p ravenrs-app-requests
```

```bash
cargo test --manifest-path camadas/app/Cargo.toml -p ravenrs-app --test suite manifest::
```

```bash
cargo test --manifest-path camadas/app/Cargo.toml -p ravenrs-app-sqlite --test suite space::a_database_held_by_another_connection_is_a_temporary_failure
```

```bash
cd examples/contracts/associacao && cargo run && cargo test
```

```bash
cd examples/contracts/cursos && cargo run && cargo test
```

They cover C02 as far as `master` goes, the minimum of C06 and C07, C19, the failure meanings of contract 3 and the module checks of contract 1. Every other scenario is followed in its owner issue, in the table above, with its checklist; none is claimed done here.

The `ravenrs-mcp` server answers the same questions: `app_contracts` lists the scenarios and the groups with their owners, and `parity_status` with `document: application` reads [APP-PARITY.md](APP-PARITY.md).

## What a pull request shows

1. The scenarios it serves, its implementation issue and the version or commit of what it depends on.
2. The public contract and a compiling example of an outside application configuring and using it; configuration kept apart from domain code.
3. The behavior of UI, service and worker, with failures, rollback and resume where they apply.
4. A matrix of hosts, databases and providers: implemented and tested, partial, not supported or planned, with the command that checked it.
5. Tests and steps anyone can repeat with synthetic data.
6. The rows of [APP-PARITY.md](APP-PARITY.md) and this page updated in the same change; two uses from different sectors once the package is consumable.
