//! What an application adds to the entities of the finances goes along to the records they make,
//! and the words of those records are the application's (#1137). In memory, in SQLite and, when
//! `RAVENRS_POSTGRES_URL` says where one is, in PostgreSQL.
#![allow(clippy::expect_used)]

use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, MemoryDatabase, ObjectSpace, Query, Value};
use ravenrs_app_library::finance::{
    self, COMMITMENT, Finance, FinanceWords, LEDGER_ENTRY, SETTLEMENT, SettleInput,
};
use ravenrs_app_postgres::{PostgresBackend, PostgresDatabase};
use ravenrs_app_sql::SqlBackend;
use ravenrs_app_sqlite::{SqliteDatabase, TableMap};
use ravenrs_criteria::DateTime;
use rusqlite::Connection;

type Maker = Rc<dyn Fn() -> Box<dyn ObjectSpace>>;

/// The entities of the finances as a church has them: bills and entries of a congregation, and
/// bills with notes.
fn entities() -> Vec<EntityInfo> {
    finance::entities()
        .into_iter()
        .map(|entity| match entity.name.as_str() {
            COMMITMENT => entity
                .field(FieldInfo::new("congregation_id", FieldKind::Integer))
                .field(FieldInfo::new("notes", FieldKind::Text)),
            LEDGER_ENTRY => entity.field(FieldInfo::new("congregation_id", FieldKind::Integer)),
            _ => entity,
        })
        .collect()
}

fn memory() -> Maker {
    let database = MemoryDatabase::new(entities()).expect("entities fit");
    Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>)
}

fn sqlite() -> Maker {
    let connection = Rc::new(Connection::open_in_memory().expect("a database"));
    let mut builder = SqliteDatabase::builder(connection);
    for entity in entities() {
        let table = entity.name.to_lowercase();
        builder = builder.managed(entity, TableMap::new(table)).expect("a table");
    }
    let database = builder.build();
    Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>)
}

fn postgres(url: &str) -> Maker {
    static RUNS: AtomicUsize = AtomicUsize::new(0);
    let schema = format!("finance_extended_{}_{}", std::process::id(), RUNS.fetch_add(1, Ordering::Relaxed));
    let backend = PostgresBackend::connect(url).expect("connects");
    backend
        .batch(&format!(
            "DROP SCHEMA IF EXISTS {schema} CASCADE; CREATE SCHEMA {schema}; SET search_path TO {schema}"
        ))
        .expect("a schema");
    let mut builder = PostgresDatabase::builder(backend);
    for entity in entities() {
        let table = entity.name.to_lowercase();
        builder = builder.managed(entity, TableMap::new(table)).expect("a table");
    }
    let database = builder.build();
    Rc::new(move || Box::new(database.space()) as Box<dyn ObjectSpace>)
}

fn every(test: impl Fn(&Maker)) {
    test(&memory());
    test(&sqlite());
    if let Ok(url) = std::env::var("RAVENRS_POSTGRES_URL") {
        test(&postgres(&url));
    }
}

fn today() -> DateTime {
    DateTime::from_ymd(2026, 11, 21).expect("a date")
}

/// A bill of 300,00 of congregation 7, with a note.
fn bill(maker: &Maker) -> Value {
    let mut space = maker();
    let mut bill = space.new_object(COMMITMENT).expect("bill");
    bill.set("description", "Luz");
    bill.set("kind", "payable");
    bill.set("amount", 30_000.0);
    bill.set("due_on", Value::Date(today()));
    bill.set("congregation_id", 7.0);
    bill.set("notes", "Conta do templo");
    let key = bill.get("id");
    space.insert(bill).expect("kept");
    space.commit().expect("kept");
    key
}

fn number(key: &Value) -> String {
    ravenrs_app::key_text(key).expect("a key")
}

#[test]
fn a_settlement_gives_its_entry_what_the_application_added_in_its_words() {
    every(|maker| {
        let key = bill(maker);
        let finance = Finance::new().words(FinanceWords::pt_br());
        let mut space = maker();
        let settlement =
            finance.settle(&mut *space, &key, SettleInput::new(today(), 30_000), today()).expect("settles");
        let entry = space.find(LEDGER_ENTRY, &settlement.get("entry_id")).expect("reads").expect("there");
        assert_eq!(entry.get("congregation_id"), Value::Number(7.0));
        assert_eq!(entry.text("description"), format!("Luz · baixa da conta #{}", number(&key)));
    });
}

#[test]
fn a_reversal_gives_the_entry_that_takes_it_back_the_same_congregation() {
    every(|maker| {
        let key = bill(maker);
        let finance = Finance::new().words(FinanceWords::pt_br());
        let mut space = maker();
        let settlement =
            finance.settle(&mut *space, &key, SettleInput::new(today(), 10_000), today()).expect("settles");
        finance
            .reverse(&mut *space, &settlement.get("id"), "Pago em duplicidade", today())
            .expect("reverses");
        let back = space
            .query(LEDGER_ENTRY, &Query::all())
            .expect("reads")
            .into_iter()
            .find(|entry| entry.get("reverses_id") != Value::Null)
            .expect("the reversal");
        assert_eq!(back.get("congregation_id"), Value::Number(7.0));
        assert_eq!(back.text("description"), format!("Estorno · Luz · baixa da conta #{}", number(&key)));
        let kept = space.find(SETTLEMENT, &settlement.get("id")).expect("reads").expect("there");
        assert_ne!(kept.get("reversed_on"), Value::Null);
    });
}

#[test]
fn each_installment_keeps_the_congregation_and_the_notes_of_the_bill() {
    every(|maker| {
        let key = bill(maker);
        let finance = Finance::new().words(FinanceWords::pt_br());
        let mut space = maker();
        let parts = finance.split(&mut *space, &key, 3, today()).expect("splits");
        let names: Vec<String> = parts.iter().map(|part| part.text("description")).collect();
        assert_eq!(names, ["Luz · parcela 1/3", "Luz · parcela 2/3", "Luz · parcela 3/3"]);
        for part in space.query(COMMITMENT, &Query::all()).expect("reads") {
            assert_eq!(part.get("congregation_id"), Value::Number(7.0), "{}", part.text("description"));
            assert_eq!(part.text("notes"), "Conta do templo");
        }
        finance.cancel(&mut *space, &key).expect("cancels");
        let left = space.find(COMMITMENT, &key).expect("reads").expect("there");
        assert_eq!(left.text("status"), "cancelled");
    });
}

#[test]
fn the_functions_and_the_default_still_write_in_english() {
    every(|maker| {
        let key = bill(maker);
        let mut space = maker();
        let settlement =
            finance::settle(&mut *space, &key, SettleInput::new(today(), 30_000), today()).expect("settles");
        let entry = space.find(LEDGER_ENTRY, &settlement.get("entry_id")).expect("reads").expect("there");
        assert_eq!(entry.text("description"), "Settlement of Luz");
        assert_eq!(Finance::default(), Finance::new().words(FinanceWords::english()));
    });
    let words = FinanceWords::english()
        .settlement("Paid: {bill} #{key}")
        .reversal("Undone: {entry}")
        .installment("{bill} {n} of {of}");
    every(|maker| {
        let key = bill(maker);
        let finance = Finance::new().words(words.clone());
        let mut space = maker();
        let parts = finance.split(&mut *space, &key, 2, today()).expect("splits");
        assert_eq!(parts[1].text("description"), "Luz 2 of 2");
        let settlement = finance
            .settle(&mut *space, &parts[0].get("id"), SettleInput::new(today(), 15_000), today())
            .expect("settles");
        let entry = space.find(LEDGER_ENTRY, &settlement.get("entry_id")).expect("reads").expect("there");
        assert_eq!(entry.text("description"), format!("Paid: Luz 1 of 2 #{}", number(&parts[0].get("id"))));
    });
}
