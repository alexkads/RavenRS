//! The contract every [`ObjectSpace`] adapter keeps, as a battery any adapter runs with one call:
//! SQLite, PostgreSQL, PostgREST and the ones to come behave the same before they are called
//! supported.
//!
//! An adapter says how to make fresh storage for a case, and how to reach the same storage a second
//! time, as another program would. Each case makes its own entities and storage and does not depend
//! on the order of the others. What an adapter does not guarantee is declared in its
//! [`Capabilities`], and the case then checks that it fails the declared way, never that it passed.
//!
//! ```
//! use ravenrs_app::{EntityInfo, MemoryDatabase, ObjectSpace, SpaceMaker};
//! use ravenrs_app_testkit::contract::{self, Adapter, Capabilities, Store};
//! use std::rc::Rc;
//!
//! struct Memory;
//! impl Adapter for Memory {
//!     fn name(&self) -> &str {
//!         "memory"
//!     }
//!     fn capabilities(&self) -> Capabilities {
//!         Capabilities::MEMORY
//!     }
//!     fn open(&self, _case: &str, entities: &[EntityInfo]) -> Result<Store, String> {
//!         let database = MemoryDatabase::new(entities.to_vec()).map_err(|e| e.to_string())?;
//!         let space: SpaceMaker = Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>);
//!         Ok(Store { space: space.clone(), again: space })
//!     }
//! }
//!
//! let report = contract::run(&Memory);
//! assert!(report.passed.len() > 10);
//! ```

use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use ravenrs_app::{
    Access, AuditMode, AuditSettings, AuditTrail, AuditedObjectSpace, Criteria, EntityInfo, EnumOption,
    FieldInfo, FieldKind, Identity, ObjectSpace, Operation, PermissionPolicy, Query, Role, RoleMerge, Rule,
    SECURITY_AUDIT_ENTRY, SecuredObjectSpace, SecurityContext, SpaceError, SpaceEvent, SpaceMaker,
    StateMachine, UserDirectory, Value, audit_entity, security_entities,
};
use ravenrs_app::{CONTEXT_SAVE, RuleWords, validate};
use ravenrs_criteria::DateTime;

/// What happens when two programs make a record at once on the same storage, each numbering keys
/// on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyRace {
    /// They get different keys: the storage hands them out.
    Distinct,
    /// Both take the same next key, and the second commit fails as a whole, with nothing written:
    /// one program at a time should create records there.
    SecondCommitFails,
}

/// What an adapter guarantees where adapters differ. A case whose guarantee is missing checks that
/// the adapter fails or behaves the declared way, and is reported as a limitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Capabilities {
    /// Two programs creating records at once.
    pub keys: KeyRace,
    /// On an entity with a [row version](ravenrs_app::FieldInfo::row_version), a change to a
    /// record another program kept since it was read, or deleting it as it was read
    /// ([`ObjectSpace::delete_read`](ravenrs_app::ObjectSpace::delete_read)), is refused as a
    /// [`SpaceError::Outdated`]; without it, the last commit wins.
    pub lost_updates_detected: bool,
}

impl Capabilities {
    /// `MemoryDatabase`: one program, so its spaces share the numbering.
    pub const MEMORY: Self = Self { keys: KeyRace::Distinct, lost_updates_detected: true };
    /// `ravenrs-app-sqlite`.
    pub const SQLITE: Self = Self { keys: KeyRace::SecondCommitFails, lost_updates_detected: true };
    /// `ravenrs-app-postgres`.
    pub const POSTGRES: Self = Self { keys: KeyRace::SecondCommitFails, lost_updates_detected: true };
    /// `ravenrs-app-postgrest`.
    pub const POSTGREST: Self = Self { keys: KeyRace::SecondCommitFails, lost_updates_detected: true };

    /// Every adapter that comes with RavenRS, by the name `docs/APP-PARITY.md` gives it.
    pub const ALL: [(&'static str, Self); 4] = [
        ("MemoryDatabase", Self::MEMORY),
        ("ravenrs-app-sqlite", Self::SQLITE),
        ("ravenrs-app-postgres", Self::POSTGRES),
        ("ravenrs-app-postgrest", Self::POSTGREST),
    ];

    /// The two cells this adapter's row has in the table of `docs/APP-PARITY.md`.
    pub fn cells(self) -> [&'static str; 2] {
        [
            match self.keys {
                KeyRace::Distinct => "different keys",
                KeyRace::SecondCommitFails => "the second commit fails",
            },
            if self.lost_updates_detected { "conflict" } else { "the last commit wins" },
        ]
    }
}

/// Storage made for one case.
pub struct Store {
    /// Units of work over it.
    pub space: SpaceMaker,
    /// Units of work over the same records as another program would have them: another connection,
    /// with its own numbering of keys. An adapter that only lives in one program gives `space` again.
    pub again: SpaceMaker,
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Store").finish_non_exhaustive()
    }
}

/// An adapter under the contract.
pub trait Adapter {
    /// What reports call it.
    fn name(&self) -> &str;
    /// What it guarantees where adapters differ.
    fn capabilities(&self) -> Capabilities;
    /// Fresh, empty storage for these entities, apart from every other case's. `case` is short,
    /// lowercase and fit for a table or schema name.
    fn open(&self, case: &str, entities: &[EntityInfo]) -> Result<Store, String>;
}

/// What a run found.
#[derive(Debug, Default)]
pub struct Report {
    /// The cases that passed in full.
    pub passed: Vec<&'static str>,
    /// The cases that met a limitation the adapter declared, and behaved as declared.
    pub limited: Vec<(&'static str, &'static str)>,
}

type Case = fn(&dyn Adapter) -> Result<Outcome, String>;

/// How a case ended when it did not fail.
enum Outcome {
    Passed,
    Limited(&'static str),
}

/// Every case, by name.
const CASES: [(&str, Case); 18] = [
    ("types", types),
    ("filters_and_order", filters_and_order),
    ("pages_only_and_calculated", pages_only_and_calculated),
    ("uncommitted_is_seen_and_rollback", uncommitted_is_seen_and_rollback),
    ("all_or_nothing", all_or_nothing),
    ("gone_record_conflicts", gone_record_conflicts),
    ("state_machine", state_machine),
    ("sealed_and_amendment", sealed_and_amendment),
    ("period_closing", period_closing),
    ("rules_and_watchers", rules_and_watchers),
    ("audit_in_the_same_commit", audit_in_the_same_commit),
    ("permission_denied", permission_denied),
    ("keys_from_two_programs", keys_from_two_programs),
    ("update_from_two_programs", update_from_two_programs),
    ("delete_what_another_changed", delete_what_another_changed),
    ("aggregate_revision", aggregate_revision),
    ("delete", delete),
    ("decimals", decimals),
];

/// The names of the cases, in the order they run, for [`run_only`].
pub fn cases() -> Vec<&'static str> {
    CASES.iter().map(|(name, _)| *name).collect()
}

/// Runs every case on the adapter, each on storage of its own, and says what passed and what met a
/// declared limitation. Panics with every case that failed and why, after running them all.
pub fn run(adapter: &dyn Adapter) -> Report {
    run_only(adapter, |_| true)
}

/// As [`run`], with only the cases whose name `which` accepts.
pub fn run_only(adapter: &dyn Adapter, which: impl Fn(&str) -> bool) -> Report {
    let mut report = Report::default();
    let mut failed = Vec::new();
    for (name, case) in CASES {
        if !which(name) {
            continue;
        }
        match catch_unwind(AssertUnwindSafe(|| case(adapter))) {
            Ok(Ok(Outcome::Passed)) => report.passed.push(name),
            Ok(Ok(Outcome::Limited(why))) => report.limited.push((name, why)),
            Ok(Err(why)) => failed.push(format!("{name}: {why}")),
            Err(panic) => {
                let why = panic
                    .downcast_ref::<String>()
                    .cloned()
                    .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
                    .unwrap_or_default();
                failed.push(format!("{name}: {why}"));
            }
        }
    }
    for (name, why) in &report.limited {
        eprintln!("{}: {name} is a declared limitation: {why}", adapter.name());
    }
    assert!(failed.is_empty(), "{} broke the contract:\n{}", adapter.name(), failed.join("\n"));
    report
}

/// Fails the case with this, unless it holds.
macro_rules! ensure {
    ($holds:expr, $($why:tt)+) => {
        if !$holds {
            return Err(format!($($why)+));
        }
    };
}

/// Fails the case unless the two are equal.
macro_rules! same {
    ($left:expr, $right:expr) => {{
        let (left, right) = (&$left, &$right);
        if left != right {
            return Err(format!("{} is {left:?}, not {right:?}", stringify!($left)));
        }
    }};
    ($left:expr, $right:expr, $what:expr) => {{
        let (left, right) = (&$left, &$right);
        if left != right {
            return Err(format!("{}: {left:?}, not {right:?}", $what));
        }
    }};
}

fn wrong(error: impl fmt::Display) -> String {
    error.to_string()
}

fn store(adapter: &dyn Adapter, case: &str, entities: &[EntityInfo]) -> Result<Store, String> {
    adapter.open(case, entities).map_err(|why| format!("the storage could not be made: {why}"))
}

fn add(space: &mut dyn ObjectSpace, entity: &str, values: &[(&str, Value)]) -> Result<Value, String> {
    let mut object = space.new_object(entity).map_err(wrong)?;
    for (field, value) in values {
        object.set(field, value.clone());
    }
    let key = object.get("id");
    space.save(object).map_err(wrong)?;
    Ok(key)
}

fn count(space: &dyn ObjectSpace, entity: &str) -> Result<usize, String> {
    space.query(entity, &Query::all()).map(|found| found.len()).map_err(wrong)
}

fn names(space: &dyn ObjectSpace, entity: &str, query: &Query) -> Result<Vec<String>, String> {
    let found = space.query(entity, query).map_err(wrong)?;
    Ok(found
        .iter()
        .map(|object| match object.get("name") {
            Value::Text(text) => text,
            other => format!("{other:?}"),
        })
        .collect())
}

fn filtered(text: &str) -> Query {
    Query::all().filter(Criteria::parse(text).unwrap_or_else(|e| panic!("{text}: {e}")))
}

/// A plain record, with what filters and pages need.
fn plain() -> EntityInfo {
    EntityInfo::new("Plain")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).caption("Nome").default_property())
        .field(FieldInfo::new("seats", FieldKind::Integer))
        .field(FieldInfo::new("rate", FieldKind::Decimal(2)))
        .field(FieldInfo::new("active", FieldKind::Boolean))
        .field(FieldInfo::new("twice", FieldKind::Integer).calculated("[seats] * 2"))
}

/// A plain record with a version, so that keeping over another program's is refused.
fn versioned() -> EntityInfo {
    plain().field(FieldInfo::new("version", FieldKind::Integer).row_version())
}

fn three_plain(space: &mut dyn ObjectSpace) -> Result<(), String> {
    for (name, seats, rate, active) in
        [("Alfa", 1.0, 0.5, true), ("Beta", 2.0, 2.5, false), ("Gama", 3.0, 3.0, true)]
    {
        add(
            space,
            "Plain",
            &[
                ("name", name.into()),
                ("seats", Value::Number(seats)),
                ("rate", Value::Number(rate)),
                ("active", Value::Bool(active)),
            ],
        )?;
    }
    space.commit().map_err(wrong)
}

fn types(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let entity = EntityInfo::new("Kinds")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("whole", FieldKind::Integer))
        .field(FieldInfo::new("rate", FieldKind::Decimal(2)))
        .field(FieldInfo::new("cost", FieldKind::Money))
        .field(FieldInfo::new("on", FieldKind::Boolean))
        .field(FieldInfo::new("day", FieldKind::Date))
        .field(FieldInfo::new("moment", FieldKind::DateTime))
        .field(FieldInfo::new("text", FieldKind::Text));
    let store = store(adapter, "types", &[entity])?;
    let day = DateTime::parse("2026-11-13").ok_or("a date")?;
    let moment = DateTime::parse("2026-11-13 14:35:20").ok_or("a moment")?;
    let full = [
        ("whole", Value::Number(-42.0)),
        ("rate", Value::Number(16.47)),
        ("cost", Value::Number(1_234_567.0)),
        ("on", Value::Bool(true)),
        ("day", Value::Date(day)),
        ("moment", Value::Date(moment)),
        ("text", "Ação, 日本語, emoji 🦀, aspas \" e ' e vírgula, (parênteses)".into()),
    ];
    let mut space = (store.space)();
    let kept = add(&mut *space, "Kinds", &full)?;
    let empty = add(&mut *space, "Kinds", &[])?;
    let off = add(&mut *space, "Kinds", &[("on", Value::Bool(false)), ("whole", Value::Number(0.0))])?;
    space.commit().map_err(wrong)?;
    let reader = (store.space)();
    let found = reader.find("Kinds", &kept).map_err(wrong)?.ok_or("the record is not found by its key")?;
    for (field, value) in &full {
        same!(found.get(field), *value, field.to_string());
    }
    let nothing = reader.find("Kinds", &empty).map_err(wrong)?.ok_or("the empty record is not found")?;
    for (field, _) in &full {
        same!(nothing.get(field), Value::Null, format!("{field} left empty"));
    }
    let zero = reader.find("Kinds", &off).map_err(wrong)?.ok_or("the third record is not found")?;
    same!(zero.get("on"), Value::Bool(false));
    same!(zero.get("whole"), Value::Number(0.0));
    same!(reader.find("Kinds", &Value::Number(999.0)).map_err(wrong)?, None, "a key nobody has");
    Ok(Outcome::Passed)
}

fn filters_and_order(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "filters", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    let space = (store.space)();
    let run = |text: &str| names(&*space, "Plain", &filtered(text));
    same!(run("[seats] > 1")?, ["Beta", "Gama"]);
    same!(run("[rate] > 2")?, ["Beta", "Gama"], "a whole number against a decimal");
    same!(run("[rate] = 2.5")?, ["Beta"]);
    same!(run("[active] = True")?, ["Alfa", "Gama"]);
    same!(run("[name] Like 'B%'")?, ["Beta"]);
    same!(run("[name] In ('Alfa', 'Gama')")?, ["Alfa", "Gama"]);
    same!(run("[seats] Between(2, 3)")?, ["Beta", "Gama"]);
    same!(run("[seats] >= 2 And [active] = False")?, ["Beta"]);
    same!(run("[seats] = 1 Or [seats] = 3")?, ["Alfa", "Gama"]);
    same!(run("Not [active]")?, ["Beta"]);
    same!(run("[name] = 'Ninguém'")?, Vec::<String>::new());
    let unknown = space.query("Plain", &filtered("[nope] = 1"));
    ensure!(
        matches!(unknown, Err(SpaceError::BadQuery(_))),
        "a filter on a field nobody has gave {unknown:?}"
    );
    let unknown = space.query("Plain", &Query::all().sort("nope", true));
    ensure!(matches!(unknown, Err(SpaceError::BadQuery(_))), "a sort on a field nobody has gave {unknown:?}");
    same!(names(&*space, "Plain", &Query::all().sort("seats", false))?, ["Gama", "Beta", "Alfa"]);
    same!(
        names(&*space, "Plain", &Query::all().sort("active", true).sort("name", false))?,
        ["Beta", "Gama", "Alfa"]
    );
    let mut space_w = (store.space)();
    add(
        &mut *space_w,
        "Plain",
        &[("name", "B'; DROP TABLE plain; --".into()), ("seats", Value::Number(9.0))],
    )?;
    space_w.commit().map_err(wrong)?;
    same!(run("[name] = 'B''; DROP TABLE plain; --'")?, ["B'; DROP TABLE plain; --"], "data stays data");
    same!(count(&*space, "Plain")?, 4);
    Ok(Outcome::Passed)
}

fn pages_only_and_calculated(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "pages", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    let space = (store.space)();
    let page = Query { limit: Some(1), offset: 1, ..Query::all() };
    same!(names(&*space, "Plain", &page)?, ["Beta"]);
    same!(names(&*space, "Plain", &Query { offset: 2, ..Query::all() })?, ["Gama"]);
    same!(names(&*space, "Plain", &Query { limit: Some(2), ..Query::all() })?, ["Alfa", "Beta"]);
    same!(names(&*space, "Plain", &Query { offset: 5, ..Query::all() })?, Vec::<String>::new());
    let only = Query { only: Some(vec!["name".into()]), ..Query::all() };
    let few = space.query("Plain", &only).map_err(wrong)?;
    same!(few.len(), 3);
    same!(few[0].get("name"), Value::Text("Alfa".into()));
    ensure!(!matches!(few[0].get("id"), Value::Null), "the key comes with only: {:?}", few[0]);
    same!(few[0].get("seats"), Value::Null, "a field left out by only");
    let all = space.query("Plain", &Query::all()).map_err(wrong)?;
    same!(all[2].get("twice"), Value::Number(6.0), "calculated");
    same!(
        names(&*space, "Plain", &filtered("[twice] > 2"))?,
        ["Beta", "Gama"],
        "filtered on a calculated field"
    );
    Ok(Outcome::Passed)
}

fn uncommitted_is_seen_and_rollback(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "pending", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    let mut space = (store.space)();
    add(&mut *space, "Plain", &[("name", "Delta".into()), ("seats", Value::Number(4.0))])?;
    same!(names(&*space, "Plain", &filtered("[seats] > 2"))?, ["Gama", "Delta"], "a space sees what waits");
    same!(count(&*(store.space)(), "Plain")?, 3, "another space does not");
    let alfa = space.query("Plain", &filtered("[name] = 'Alfa'")).map_err(wrong)?;
    let key = alfa.first().ok_or("Alfa")?.get("id");
    space.delete("Plain", &key).map_err(wrong)?;
    let mut beta = space.query("Plain", &filtered("[name] = 'Beta'")).map_err(wrong)?.remove(0);
    beta.set("name", "Beta 2");
    space.save(beta).map_err(wrong)?;
    same!(
        names(&*space, "Plain", &Query::all())?,
        ["Beta 2", "Gama", "Delta"],
        "new, changed and deleted, waiting"
    );
    ensure!(space.is_modified(), "a space with changes says so");
    space.rollback();
    ensure!(!space.is_modified(), "after a rollback nothing waits");
    same!(names(&*space, "Plain", &Query::all())?, ["Alfa", "Beta", "Gama"], "all thrown away");
    same!(count(&*(store.space)(), "Plain")?, 3, "nothing reached the storage");
    Ok(Outcome::Passed)
}

/// A commit with a new record and an update of a record another program deletes after the update
/// was saved and before the commit, so the update finds nothing to change.
fn half_good(store: &Store, space: &mut dyn ObjectSpace) -> Result<(), String> {
    let gone = space.query("Plain", &filtered("[name] = 'Alfa'")).map_err(wrong)?;
    let mut gone = gone.into_iter().next().ok_or("Alfa")?;
    let key = gone.get("id");
    add(space, "Plain", &[("name", "Nova".into())])?;
    gone.set("seats", Value::Number(10.0));
    space.save(gone).map_err(wrong)?;
    let mut other = (store.again)();
    other.delete("Plain", &key).map_err(wrong)?;
    other.commit().map_err(wrong)
}

fn all_or_nothing(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "allornothing", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    let mut space = (store.space)();
    half_good(&store, &mut *space)?;
    let failed = space.commit();
    ensure!(failed.is_err(), "a commit whose second change fails went through");
    same!(
        names(&*(store.space)(), "Plain", &Query::all())?,
        ["Beta", "Gama"],
        "nothing of the commit stayed"
    );
    space.rollback();
    add(&mut *space, "Plain", &[("name", "Depois".into())])?;
    space.commit().map_err(|e| format!("the storage does not work after a failed commit: {e}"))?;
    same!(count(&*(store.space)(), "Plain")?, 3);
    Ok(Outcome::Passed)
}

fn gone_record_conflicts(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "gone", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    let mut space = (store.space)();
    let mut beta = space.query("Plain", &filtered("[name] = 'Beta'")).map_err(wrong)?.remove(0);
    let key = beta.get("id");
    beta.set("seats", Value::Number(9.0));
    space.save(beta).map_err(wrong)?;
    // Deleted after the update was saved: `save` decides between a new record and an update when
    // it is called, so a record already gone by then would be made again.
    let mut other = (store.again)();
    other.delete("Plain", &key).map_err(wrong)?;
    other.commit().map_err(wrong)?;
    let error = space.commit();
    ensure!(matches!(error, Err(SpaceError::Conflict(_))), "an update of a deleted record gave {error:?}");
    same!(
        names(&*(store.space)(), "Plain", &Query::all())?,
        ["Alfa", "Gama"],
        "the deleted record stays deleted"
    );
    Ok(Outcome::Passed)
}

fn order() -> EntityInfo {
    EntityInfo::new("Order")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).caption("Nome").default_property())
        .field(FieldInfo::new(
            "state",
            FieldKind::Enum(vec![EnumOption::new("o", "Open"), EnumOption::new("c", "Closed")]),
        ))
        .rule(Rule::required("name"))
        .state_machine(
            StateMachine::new("state")
                .state("o", "Open")
                .state("c", "Closed")
                .start("o")
                .transition("o", "c", "Close"),
        )
}

fn state_machine(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "states", &[order()])?;
    let mut space = (store.space)();
    let key = add(&mut *space, "Order", &[("name", "Um".into()), ("state", "o".into())])?;
    space.commit().map_err(wrong)?;
    let mut space = (store.space)();
    let mut found = space.find("Order", &key).map_err(wrong)?.ok_or("the order")?;
    found.set("state", "c");
    space.save(found).map_err(wrong)?;
    space.commit().map_err(|e| format!("a transition the machine has was refused: {e}"))?;
    let mut space = (store.space)();
    let mut found = space.find("Order", &key).map_err(wrong)?.ok_or("the order")?;
    found.set("state", "o");
    let refused = space.save(found).and_then(|()| space.commit());
    ensure!(refused.is_err(), "a transition the machine does not have went through");
    let kept = (store.space)().find("Order", &key).map_err(wrong)?.ok_or("the order")?;
    same!(kept.get("state"), Value::Text("c".into()));
    Ok(Outcome::Passed)
}

/// A sealed record is refused when changed directly, and an amendment with its reason changes it in
/// the same commit and is kept as written (#856).
fn sealed_and_amendment(adapter: &dyn Adapter) -> Result<Outcome, String> {
    use ravenrs_app::{Amendment, Seal};
    let lesson = EntityInfo::new("Lesson")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("status", FieldKind::Text))
        .field(FieldInfo::new("present", FieldKind::Integer))
        .sealed(Seal::when("[status] = 'closed'"));
    let correction = EntityInfo::new("LessonCorrection")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("lesson_id", FieldKind::Reference("Lesson".into())))
        .field(FieldInfo::new("present", FieldKind::Integer))
        .field(FieldInfo::new("reason", FieldKind::LongText))
        .field(FieldInfo::new("previous", FieldKind::LongText))
        .amends(
            Amendment::correction("Lesson", "lesson_id")
                .copies(["present"])
                .reason("reason", 10)
                .before("previous"),
        );
    let store = store(adapter, "sealed", &[lesson, correction])?;
    let mut space = (store.space)();
    let key = add(&mut *space, "Lesson", &[("status", "closed".into()), ("present", Value::Number(3.0))])?;
    space.commit().map_err(wrong)?;

    let mut space = (store.space)();
    let mut found = space.find("Lesson", &key).map_err(wrong)?.ok_or("the lesson")?;
    found.set("present", 9.0);
    let refused = space.save(found).and_then(|()| space.commit());
    ensure!(refused.is_err(), "a closed record was changed directly");

    let correct = |reason: &str| -> Result<(), String> {
        let mut space = (store.space)();
        let mut object = space.new_object("LessonCorrection").map_err(wrong)?;
        object.set("lesson_id", key.clone());
        object.set("present", 5.0);
        object.set("reason", reason);
        space.insert(object).map_err(wrong)?;
        space.commit().map_err(wrong)
    };
    ensure!(correct("curta").is_err(), "a correction with a short reason went through");
    correct("lista de presença errada").map_err(|e| format!("a justified correction was refused: {e}"))?;
    let kept = (store.again)().find("Lesson", &key).map_err(wrong)?.ok_or("the lesson")?;
    same!(kept.integer("present"), Some(5));
    let mut written = (store.space)()
        .query("LessonCorrection", &Query::all())
        .map_err(wrong)?
        .pop()
        .ok_or("the correction")?;
    ensure!(written.text("previous").contains("\"present\":3"), "what was before is not kept");

    let mut space = (store.space)();
    written.set("reason", "outro motivo qualquer");
    let refused = space.save(written).and_then(|()| space.commit());
    ensure!(refused.is_err(), "a kept correction was changed");
    Ok(Outcome::Passed)
}

/// An approved period freezes its records until it is reopened with a reason; versions come in
/// sequence and, once kept, change only to reopened (#855).
fn period_closing(adapter: &dyn Adapter) -> Result<Outcome, String> {
    use ravenrs_app::{MemoryAttachmentStore, PeriodClosing, approve, closing_key, reopen};
    let closing = PeriodClosing::new("TermClosing")
        .freezes("Lesson", "[term_id]")
        .freezes("Presence", "[lesson_id.term_id]")
        .requires_none("Lesson", "[status] = 'draft'")
        .reopen_reason(10);
    let term = EntityInfo::new("Term")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text))
        .period_closing(closing.clone());
    let lesson = EntityInfo::new("Lesson")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("term_id", FieldKind::Reference("Term".into())))
        .field(FieldInfo::new("status", FieldKind::Text));
    let presence = EntityInfo::new("Presence")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("lesson_id", FieldKind::Reference("Lesson".into())))
        .field(FieldInfo::new("name", FieldKind::Text));
    let versions = closing.versions_entity(&term);
    let store = store(adapter, "closing", &[term, lesson, presence, versions])?;
    let files = MemoryAttachmentStore::default();
    let mut space = (store.space)();
    let term_key = add(&mut *space, "Term", &[("name", "1º semestre".into())])?;
    let lesson_key =
        add(&mut *space, "Lesson", &[("term_id", term_key.clone()), ("status", "draft".into())])?;
    add(&mut *space, "Presence", &[("lesson_id", lesson_key.clone()), ("name", "Ana".into())])?;
    space.commit().map_err(wrong)?;

    let mut space = (store.space)();
    ensure!(
        approve(&mut *space, &files, "Term", &term_key, b"pdf", "ana").is_err(),
        "a term with a draft lesson was approved"
    );
    same!(count(&*(store.space)(), "TermClosing")?, 0, "a refused approval left a version");
    let mut space = (store.space)();
    let mut found = space.find("Lesson", &lesson_key).map_err(wrong)?.ok_or("the lesson")?;
    found.set("status", "done");
    space.save(found).map_err(wrong)?;
    space.commit().map_err(wrong)?;

    // The commit asks what the closing requires none of too, not only `approve`: a version written
    // with a draft lesson of the term waiting, or one written straight past `approve`, is refused.
    let direct = |space: &mut dyn ObjectSpace| -> Result<(), String> {
        let mut version = space.new_object("TermClosing").map_err(wrong)?;
        version.set("id", Value::Text(closing_key(&term_key, 1).ok_or("the key")?));
        version.set("period", term_key.clone());
        version.set("version", 1.0);
        version.set("digest", "b".repeat(64));
        version.set("document", "1");
        version.set("status", "current");
        space.insert(version).map_err(wrong)
    };
    let mut space = (store.space)();
    add(&mut *space, "Lesson", &[("term_id", term_key.clone()), ("status", "draft".into())])?;
    direct(&mut *space)?;
    ensure!(space.commit().is_err(), "a version was kept with a draft lesson waiting in the same commit");
    space.rollback();
    same!(count(&*(store.space)(), "TermClosing")?, 0, "a refused commit left a version");
    let mut space = (store.space)();
    let late = add(&mut *space, "Lesson", &[("term_id", term_key.clone()), ("status", "draft".into())])?;
    space.commit().map_err(wrong)?;
    let mut space = (store.space)();
    direct(&mut *space)?;
    ensure!(space.commit().is_err(), "a version written past approve was kept with a draft lesson stored");
    space.rollback();
    let mut space = (store.space)();
    space.delete("Lesson", &late).map_err(wrong)?;
    space.commit().map_err(wrong)?;

    let mut space = (store.space)();
    let first = approve(&mut *space, &files, "Term", &term_key, b"pdf da 1", "ana")
        .map_err(|e| format!("approving a term with nothing open: {e}"))?;
    same!(first.integer("version"), Some(1));
    same!(first.text("digest").len(), 64, "the hash");

    let child = |name: &str| -> Result<(), String> {
        let mut space = (store.space)();
        add(&mut *space, "Presence", &[("lesson_id", lesson_key.clone()), ("name", name.into())])?;
        space.commit().map_err(wrong)
    };
    ensure!(child("Bia").is_err(), "a record was added through a reference to an approved term");
    let mut space = (store.space)();
    let mut found = space.find("Lesson", &lesson_key).map_err(wrong)?.ok_or("the lesson")?;
    found.set("status", "draft");
    let refused = space.save(found).and_then(|()| space.commit());
    ensure!(refused.is_err(), "a record of an approved term was changed");
    let mut space = (store.space)();
    let refused = space.delete("Lesson", &lesson_key).and_then(|()| space.commit());
    ensure!(refused.is_err(), "a record of an approved term was deleted");

    let first_key = Value::Text(closing_key(&term_key, 1).ok_or("the key")?);
    let mut space = (store.space)();
    let mut kept = space.find("TermClosing", &first_key).map_err(wrong)?.ok_or("the version")?;
    kept.set("digest", "0".repeat(64));
    let refused = space.save(kept).and_then(|()| space.commit());
    ensure!(refused.is_err(), "the hash of an approval was changed");
    let mut space = (store.space)();
    let refused = space.delete("TermClosing", &first_key).and_then(|()| space.commit());
    ensure!(refused.is_err(), "an approval was deleted");

    let mut space = (store.space)();
    ensure!(reopen(&mut *space, "Term", &term_key, "curto").is_err(), "a short reason reopened it");
    let mut space = (store.space)();
    reopen(&mut *space, "Term", &term_key, "faltou uma presença")
        .map_err(|e| format!("a justified reopening was refused: {e}"))?;
    child("Bia").map_err(|e| format!("a reopened term still froze its records: {e}"))?;

    let mut space = (store.space)();
    let mut ahead = space.new_object("TermClosing").map_err(wrong)?;
    ahead.set("id", Value::Text(closing_key(&term_key, 4).ok_or("the key")?));
    ahead.set("period", term_key.clone());
    ahead.set("version", 4.0);
    ahead.set("digest", "a".repeat(64));
    ahead.set("document", "1");
    ahead.set("status", "current");
    let refused = space.insert(ahead).and_then(|()| space.commit());
    ensure!(refused.is_err(), "a version out of sequence was kept");

    let mut space = (store.space)();
    let second = approve(&mut *space, &files, "Term", &term_key, b"pdf da 2", "ana")
        .map_err(|e| format!("approving again: {e}"))?;
    same!(second.integer("version"), Some(2));
    ensure!(child("Caio").is_err(), "the second approval did not freeze the term");
    Ok(Outcome::Passed)
}

/// Rules do not run by themselves: forms, the web API and actions call `validate` before keeping,
/// and a watcher on the commit can refuse it. What the adapter owes them is reading other records
/// for a rule such as `unique`, and keeping nothing when a watcher refuses.
fn rules_and_watchers(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let entity = order().rule(Rule::unique("name"));
    let store = store(adapter, "rules", std::slice::from_ref(&entity))?;
    let mut space = (store.space)();
    add(&mut *space, "Order", &[("name", "Um".into()), ("state", "o".into())])?;
    space.commit().map_err(wrong)?;
    let words = RuleWords::default();
    let mut space = (store.space)();
    let mut empty = space.new_object("Order").map_err(wrong)?;
    empty.set("state", "o");
    same!(validate(&entity, &empty, CONTEXT_SAVE, &*space, &words).len(), 1, "a missing name");
    let mut twin = space.new_object("Order").map_err(wrong)?;
    twin.set("name", "Um");
    twin.set("state", "o");
    same!(validate(&entity, &twin, CONTEXT_SAVE, &*space, &words).len(), 1, "a name another record has");
    twin.set("name", "Dois");
    same!(validate(&entity, &twin, CONTEXT_SAVE, &*space, &words).len(), 0, "a good record");
    space.on_event(Box::new(|event| match event {
        SpaceEvent::Committing(_) => Err("não hoje".to_owned()),
        _ => Ok(()),
    }));
    space.save(twin).map_err(wrong)?;
    same!(space.commit(), Err(SpaceError::Refused("não hoje".into())), "a watcher refusing");
    same!(count(&*(store.space)(), "Order")?, 1, "nothing of the refused commit stayed");
    Ok(Outcome::Passed)
}

fn with_security(entity: EntityInfo) -> Vec<EntityInfo> {
    let mut all = vec![entity];
    all.extend(security_entities());
    all
}

fn audit_in_the_same_commit(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "audit", &[plain(), audit_entity()])?;
    three_plain(&mut *(store.space)())?;
    let trail = Rc::new(AuditTrail::new(AuditSettings::new(AuditMode::Full), || "contrato".to_owned()));
    let mut audited = AuditedObjectSpace::new((store.space)(), trail.clone());
    add(&mut audited, "Plain", &[("name", "Delta".into())])?;
    audited.commit().map_err(wrong)?;
    let written = count(&*(store.space)(), SECURITY_AUDIT_ENTRY)?;
    ensure!(written > 0, "a commit left no trail");

    let mut audited = AuditedObjectSpace::new((store.space)(), trail);
    half_good(&store, &mut audited)?;
    ensure!(audited.commit().is_err(), "a commit whose second change fails went through");
    same!(count(&*(store.space)(), SECURITY_AUDIT_ENTRY)?, written, "the trail of a failed commit stayed");
    same!(count(&*(store.space)(), "Plain")?, 3, "the records of a failed commit stayed");
    Ok(Outcome::Passed)
}

fn permission_denied(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let entities = with_security(plain());
    let store = store(adapter, "denied", &entities)?;
    three_plain(&mut *(store.space)())?;
    let reader = Role::new("Leitura").policy(PermissionPolicy::ReadOnlyAll);
    let hidden = Role::new("Sem custo").policy(PermissionPolicy::AllowAll).type_permission(
        "Plain",
        [Operation::Delete],
        Access::Deny,
    );
    let directory = UserDirectory::new(store.space.clone(), Vec::new()).map_err(wrong)?;
    let as_role = |role: Role| {
        let identity = Identity::new("u", "u", vec![role]);
        let context = SecurityContext::new(identity, directory.clone(), entities.clone(), RoleMerge::AnyRole);
        SecuredObjectSpace::new((store.space)(), Rc::new(context))
    };
    let mut space = as_role(reader);
    same!(count(&space, "Plain")?, 3, "a reader reads");
    let tried = space.new_object("Plain").and_then(|object| space.save(object)).and_then(|()| space.commit());
    ensure!(matches!(tried, Err(SpaceError::Denied(_))), "a reader writing gave {tried:?}");
    let mut space = as_role(hidden);
    let first = space.query("Plain", &Query::all()).map_err(wrong)?.remove(0).get("id");
    let tried = space.delete("Plain", &first).and_then(|()| space.commit());
    ensure!(matches!(tried, Err(SpaceError::Denied(_))), "a delete the role denies gave {tried:?}");
    same!(count(&*(store.space)(), "Plain")?, 3, "nothing was written");
    Ok(Outcome::Passed)
}

fn keys_from_two_programs(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "keys", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    // Two units of work of one program never get the same key.
    let (mut a, mut b) = ((store.space)(), (store.space)());
    let (x, y) =
        (add(&mut *a, "Plain", &[("name", "X".into())])?, add(&mut *b, "Plain", &[("name", "Y".into())])?);
    ensure!(x != y, "two spaces of one program got the key {x:?}");
    a.commit().map_err(wrong)?;
    b.commit().map_err(wrong)?;
    let mut tidy = (store.space)();
    tidy.delete("Plain", &x).map_err(wrong)?;
    tidy.delete("Plain", &y).map_err(wrong)?;
    tidy.commit().map_err(wrong)?;
    let mut one = (store.space)();
    let mut two = (store.again)();
    // Each asks for the next key before the other commits.
    let first = add(&mut *one, "Plain", &[("name", "Um".into())])?;
    let second = add(&mut *two, "Plain", &[("name", "Dois".into())])?;
    let also = add(&mut *two, "Plain", &[("name", "Tres".into())])?;
    one.commit().map_err(wrong)?;
    let committed = two.commit();
    let kept = names(&*(store.space)(), "Plain", &Query::all())?;
    match adapter.capabilities().keys {
        KeyRace::Distinct => {
            ensure!(first != second && first != also, "two programs got the same key {first:?}");
            committed.map_err(wrong)?;
            same!(kept.len(), 6);
            Ok(Outcome::Passed)
        }
        KeyRace::SecondCommitFails => {
            if first != second {
                committed.map_err(wrong)?;
                same!(kept.len(), 6);
                return Ok(Outcome::Passed);
            }
            ensure!(committed.is_err(), "two records with the key {first:?}: the second commit went through");
            same!(
                kept,
                ["Alfa", "Beta", "Gama", "Um"],
                "nothing of the second commit stayed, and the first is whole"
            );
            Ok(Outcome::Limited("two programs creating records at once: the second commit fails, whole"))
        }
    }
}

fn update_from_two_programs(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "updates", &[versioned()])?;
    three_plain(&mut *(store.space)())?;
    let mut one = (store.space)();
    let mut two = (store.again)();
    let mut mine = one.query("Plain", &filtered("[name] = 'Beta'")).map_err(wrong)?.remove(0);
    let mut theirs = two.query("Plain", &filtered("[name] = 'Beta'")).map_err(wrong)?.remove(0);
    let mut other = two.query("Plain", &filtered("[name] = 'Gama'")).map_err(wrong)?.remove(0);
    let key = mine.get("id");
    theirs.set("seats", Value::Number(20.0));
    two.save(theirs).map_err(wrong)?;
    two.commit().map_err(wrong)?;
    // Another record, read before and kept after, is not in the way of anyone.
    other.set("seats", Value::Number(30.0));
    one.save(other).map_err(wrong)?;
    one.commit().map_err(|e| format!("a different record conflicted: {e}"))?;
    mine.set("seats", Value::Number(10.0));
    one.save(mine).map_err(wrong)?;
    add(&mut *one, "Plain", &[("name", "Delta".into())])?;
    let committed = one.commit();
    let reader = (store.space)();
    let kept = reader.find("Plain", &key).map_err(wrong)?.ok_or("Beta")?;
    let deltas = names(&*reader, "Plain", &filtered("[name] = 'Delta'"))?.len();
    if adapter.capabilities().lost_updates_detected {
        let expected = SpaceError::Outdated {
            entity: "Plain".into(),
            key: ravenrs_app::key_text(&key).unwrap_or_default(),
            read: 1,
            stored: Some(2),
        };
        same!(committed, Err(expected), "a lost update");
        same!(kept.get("seats"), Value::Number(20.0));
        same!(kept.get("version"), Value::Number(2.0), "one more for each keeping");
        same!(deltas, 0, "nothing of the refused commit");
        let gama = reader.query("Plain", &filtered("[name] = 'Gama'")).map_err(wrong)?.remove(0);
        same!(gama.get("version"), Value::Number(2.0));
        let alfa = reader.query("Plain", &filtered("[name] = 'Alfa'")).map_err(wrong)?.remove(0);
        same!(alfa.get("version"), Value::Number(1.0), "a new record starts at one");
        return Ok(Outcome::Passed);
    }
    committed.map_err(wrong)?;
    same!(kept.get("seats"), Value::Number(10.0), "the last commit wins");
    Ok(Outcome::Limited("an update over another program's: the last commit wins"))
}

fn delete_what_another_changed(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "deletechanged", &[versioned()])?;
    three_plain(&mut *(store.space)())?;
    let mut one = (store.space)();
    let mut two = (store.again)();
    let mine = one.query("Plain", &filtered("[name] = 'Beta'")).map_err(wrong)?.remove(0);
    let key = mine.get("id");
    let mut theirs = two.find("Plain", &key).map_err(wrong)?.ok_or("Beta")?;
    theirs.set("seats", Value::Number(20.0));
    two.save(theirs).map_err(wrong)?;
    two.commit().map_err(wrong)?;
    one.delete_read(&mine).map_err(wrong)?;
    let committed = one.commit();
    let kept = (store.space)().find("Plain", &key).map_err(wrong)?;
    // Deleting by the key alone, with no version, deletes whatever is there.
    let mut three = (store.space)();
    let gama = three.query("Plain", &filtered("[name] = 'Gama'")).map_err(wrong)?.remove(0).get("id");
    three.delete("Plain", &gama).map_err(wrong)?;
    three.commit().map_err(|e| format!("deleting by the key alone: {e}"))?;
    ensure!((store.space)().find("Plain", &gama).map_err(wrong)?.is_none(), "Gama is still there");
    if adapter.capabilities().lost_updates_detected {
        let expected = SpaceError::Outdated {
            entity: "Plain".into(),
            key: ravenrs_app::key_text(&key).unwrap_or_default(),
            read: 1,
            stored: Some(2),
        };
        same!(committed, Err(expected), "deleting what another program changed since");
        let kept = kept.ok_or("the refused delete took the record away")?;
        same!(kept.get("seats"), Value::Number(20.0), "the other program's change stays");
        // Read again, it goes.
        let mut again = (store.space)();
        let fresh = again.find("Plain", &key).map_err(wrong)?.ok_or("Beta")?;
        again.delete_read(&fresh).map_err(wrong)?;
        again.commit().map_err(|e| format!("deleting what was read again: {e}"))?;
        ensure!((store.space)().find("Plain", &key).map_err(wrong)?.is_none(), "Beta is still there");
        return Ok(Outcome::Passed);
    }
    committed.map_err(wrong)?;
    ensure!(kept.is_none(), "the record is still there");
    Ok(Outcome::Limited("deleting what another program changed since: it is deleted"))
}

/// A project with a version that keeps its tasks: any of them changing moves the project on.
fn aggregate() -> [EntityInfo; 2] {
    [
        EntityInfo::new("Project")
            .field(FieldInfo::new("id", FieldKind::Integer).key())
            .field(FieldInfo::new("name", FieldKind::Text))
            .field(FieldInfo::new("version", FieldKind::Integer).row_version())
            .field(FieldInfo::new("tasks", FieldKind::Collection("Task".into())).aggregated()),
        EntityInfo::new("Task")
            .field(FieldInfo::new("id", FieldKind::Integer).key())
            .field(FieldInfo::new("project", FieldKind::Reference("Project".into())))
            .field(FieldInfo::new("days", FieldKind::Integer)),
    ]
}

fn aggregate_revision(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "aggregate", &aggregate())?;
    let mut space = (store.space)();
    add(&mut *space, "Project", &[("name", "Obra".into())])?;
    space.commit().map_err(wrong)?;
    let project = space.query("Project", &Query::all()).map_err(wrong)?.remove(0).get("id");
    add(&mut *space, "Task", &[("project", project.clone()), ("days", Value::Number(1.0))])?;
    add(&mut *space, "Task", &[("project", project.clone()), ("days", Value::Number(2.0))])?;
    space.commit().map_err(wrong)?;
    let version = || -> Result<Value, String> {
        Ok((store.space)().find("Project", &project).map_err(wrong)?.ok_or("the project")?.get("version"))
    };
    // A plan worked out over the whole, read with the project.
    let mut planner = (store.space)();
    let read = planner.find("Project", &project).map_err(wrong)?.ok_or("the project")?;
    let mut planned = planner.query("Task", &filtered("[days] = 1")).map_err(wrong)?.remove(0);
    // Another program changes a different task meanwhile.
    let mut other = (store.again)();
    let mut theirs = other.query("Task", &filtered("[days] = 2")).map_err(wrong)?.remove(0);
    theirs.set("days", Value::Number(3.0));
    other.save(theirs).map_err(wrong)?;
    other.commit().map_err(wrong)?;
    planned.set("days", Value::Number(5.0));
    let task = planned.get("id");
    planner.save(planned).map_err(wrong)?;
    planner.save(read).map_err(wrong)?;
    let committed = planner.commit();
    let kept = (store.space)().find("Task", &task).map_err(wrong)?.ok_or("the task")?.get("days");
    if !adapter.capabilities().lost_updates_detected {
        committed.map_err(wrong)?;
        return Ok(Outcome::Limited("a plan over an old picture of an aggregate: the last commit wins"));
    }
    let expected = SpaceError::Outdated {
        entity: "Project".into(),
        key: ravenrs_app::key_text(&project).unwrap_or_default(),
        read: 2,
        stored: Some(3),
    };
    same!(committed, Err(expected), "a plan over an old picture of the whole");
    same!(kept, Value::Number(1.0), "nothing of the refused plan");
    same!(version()?, Value::Number(3.0), "one on for the tasks, one for the other change");
    // Worked out again over the current whole, it is kept, and the project moves on once.
    let mut planner = (store.space)();
    let read = planner.find("Project", &project).map_err(wrong)?.ok_or("the project")?;
    let mut planned = planner.find("Task", &task).map_err(wrong)?.ok_or("the task")?;
    planned.set("days", Value::Number(5.0));
    planner.save(planned).map_err(wrong)?;
    planner.save(read).map_err(wrong)?;
    planner.commit().map_err(|e| format!("a plan over the current whole: {e}"))?;
    same!(version()?, Value::Number(4.0), "once for the whole commit");
    Ok(Outcome::Passed)
}

fn delete(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let store = store(adapter, "deletes", &[plain()])?;
    three_plain(&mut *(store.space)())?;
    let mut space = (store.space)();
    let found = space.query("Plain", &Query::all()).map_err(wrong)?;
    for object in found.iter().take(2) {
        space.delete("Plain", &object.get("id")).map_err(wrong)?;
    }
    same!(names(&*space, "Plain", &Query::all())?, ["Gama"], "a space sees its own deletes");
    space.commit().map_err(wrong)?;
    same!(names(&*(store.space)(), "Plain", &Query::all())?, ["Gama"]);
    let mut space = (store.space)();
    let next = add(&mut *space, "Plain", &[("name", "Nova".into())])?;
    ensure!(next != found[0].get("id") && next != found[1].get("id"), "a deleted key was given again");
    Ok(Outcome::Passed)
}

fn decimals(adapter: &dyn Adapter) -> Result<Outcome, String> {
    let entity = EntityInfo::new("Rate")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("two", FieldKind::Decimal(2)))
        .field(FieldInfo::new("six", FieldKind::Decimal(6)));
    let store = store(adapter, "decimals", &[entity])?;
    let exact =
        [(0.1, "two"), (5.49, "two"), (16.47, "two"), (123_456_789.123_456, "six"), (0.000_001, "six")];
    let mut space = (store.space)();
    for (number, field) in exact {
        add(&mut *space, "Rate", &[(field, Value::Number(number))])?;
    }
    add(&mut *space, "Rate", &[("two", Value::Number(0.1 + 0.2))])?;
    space.commit().map_err(wrong)?;
    let reader = (store.space)();
    let found = reader.query("Rate", &Query::all()).map_err(wrong)?;
    for (at, (number, field)) in exact.iter().enumerate() {
        same!(found[at].get(field), Value::Number(*number), format!("{number}"));
    }
    same!(found[5].get("two"), Value::Number(0.3), "rounded to its places");
    let hits = |text: &str| reader.query("Rate", &filtered(text)).map(|found| found.len()).map_err(wrong);
    same!(hits("[two] = 16.47")?, 1);
    same!(hits("[two] > 5.49")?, 1);
    same!(hits("[six] = 0.000001")?, 1);
    let mut space = (store.space)();
    add(&mut *space, "Rate", &[("six", Value::Number(1_234_567_890.123_456))])?;
    let refused = space.commit();
    ensure!(
        matches!(refused, Err(SpaceError::Refused(_))),
        "more digits than a number keeps gave {refused:?}"
    );
    Ok(Outcome::Passed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table of `docs/APP-PARITY.md` says what [`Capabilities::ALL`] says.
    #[test]
    fn the_parity_table_says_what_the_adapters_declare() {
        let parity = include_str!("../../../docs/APP-PARITY.md");
        for (adapter, capabilities) in Capabilities::ALL {
            let row = parity
                .lines()
                .find(|line| line.starts_with(&format!("| `{adapter}` |")))
                .unwrap_or_else(|| panic!("docs/APP-PARITY.md has no contract row for {adapter}"));
            let cells: Vec<&str> = row.split('|').map(str::trim).filter(|cell| !cell.is_empty()).collect();
            let [keys, updates] = capabilities.cells();
            assert_eq!(cells.get(1), Some(&keys), "{adapter}: two programs creating records");
            assert_eq!(cells.get(2), Some(&updates), "{adapter}: an update over another's");
        }
    }
}
