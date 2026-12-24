//! What a commit says when the database refuses it, and when nobody knows how it went (#1402). The
//! database here is a script: it writes down what it is asked, and fails where the test says.
#![allow(clippy::unwrap_used)]

use std::borrow::Cow;
use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, ModelError, ObjectSpace, SpaceError, SpaceEvent, Value};
use ravenrs_app_sql::{SqlBackend, SqlDatabase, SqlError, SqlObjectSpace, SqlRows, SqlWords, TableMap};
use ravenrs_criteria::Dialect;

/// The first word of each statement that writes, in the order they came.
type Asked = Rc<RefCell<Vec<String>>>;

struct Scripted {
    asked: Asked,
    /// The first word of the statement that fails, and how it does.
    fails: (&'static str, SqlError),
}

impl Scripted {
    fn answer(&self, sql: &str) -> Result<(), SqlError> {
        let word = sql.split_whitespace().next().unwrap_or_default();
        self.asked.borrow_mut().push(word.to_owned());
        if word == self.fails.0 { Err(self.fails.1.clone()) } else { Ok(()) }
    }
}

impl SqlBackend for Scripted {
    fn dialect(&self) -> Dialect {
        Dialect::Sqlite
    }
    fn column_type(&self, _: &FieldKind) -> Cow<'static, str> {
        "TEXT".into()
    }
    fn slot(&self, at: usize) -> String {
        format!("?{at}")
    }
    fn offset_only(&self, offset: usize) -> String {
        format!(" LIMIT -1 OFFSET {offset}")
    }
    fn columns_of(&self, _: &str) -> Result<Vec<String>, SqlError> {
        Ok(Vec::new())
    }
    fn execute(&self, sql: &str, _: &[Value]) -> Result<u64, SqlError> {
        self.answer(sql).map(|()| 1)
    }
    fn batch(&self, sql: &str) -> Result<(), SqlError> {
        self.answer(sql)
    }
    /// Nothing is stored, so every record is new.
    fn query(&self, _: &str, _: &[Value]) -> Result<SqlRows, SqlError> {
        Ok(SqlRows::default())
    }
}

fn no_answer() -> SqlError {
    SqlError::NoAnswer("connection closed".to_owned())
}

/// A space with a new note waiting, over a database where this statement fails like this.
fn waiting(statement: &'static str, error: SqlError, words: SqlWords) -> (SqlObjectSpace<Scripted>, Asked) {
    let asked = Asked::default();
    let note = EntityInfo::new("Note")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("text", FieldKind::Text));
    let scripted = Scripted { asked: asked.clone(), fails: (statement, error) };
    let builder = SqlDatabase::<Scripted>::builder(scripted).words(words);
    let mut space = builder.mapped(note, TableMap::new("notes")).unwrap().build().space();
    let note = space.new_object("Note").unwrap();
    space.insert(note).unwrap();
    (space, asked)
}

#[test]
fn a_commit_with_no_answer_may_have_happened_and_keeps_its_changes() {
    let (mut space, asked) = waiting("COMMIT", no_answer(), SqlWords::default());
    let heard = Rc::new(RefCell::new(Vec::new()));
    let log = heard.clone();
    space.on_event(Box::new(move |event| {
        log.borrow_mut().push(match event {
            SpaceEvent::Committing(_) => "committing",
            SpaceEvent::Committed(_) => "committed",
            _ => "something else",
        });
        Ok(())
    }));
    let changes = space.changes();
    assert_eq!(changes.len(), 1);

    let error = space.commit().unwrap_err();

    assert!(error.may_have_happened() && !error.is_temporary(), "{error:?}");
    assert_eq!(space.changes(), changes, "still there to look at, or to throw away");
    assert_eq!(*heard.borrow(), ["committing"], "nobody is told that it happened");
    assert_eq!(asked.borrow().join(" "), "BEGIN INSERT COMMIT ROLLBACK", "and it is asked for once");
}

#[test]
fn a_connection_lost_before_the_commit_kept_nothing() {
    for (statement, sent) in [("BEGIN", "BEGIN"), ("INSERT", "BEGIN INSERT ROLLBACK")] {
        let (mut space, asked) = waiting(statement, no_answer(), SqlWords::default());
        let error = space.commit().unwrap_err();
        assert!(matches!(error, SpaceError::Storage(_)), "{statement}: {error:?}");
        assert!(!error.to_string().contains("may have"), "{statement}: {error}");
        assert_eq!(asked.borrow().join(" "), sent, "no COMMIT goes after that");
    }
}

#[test]
fn what_the_database_refuses_on_the_commit_is_an_answer() {
    let failed = |why: &str| SpaceError::Storage(why.to_owned());
    for (refused, said) in [
        (SqlError::ForeignKey, failed("something else points to this record")),
        (SqlError::Constraint, failed("a rule of the table refused it")),
        (SqlError::Other("deadlock detected".to_owned()), failed("deadlock detected")),
        (SqlError::Busy("it is locked".to_owned()), SpaceError::Temporary("it is locked".to_owned())),
    ] {
        let (mut space, _) = waiting("COMMIT", refused, SqlWords::default());
        assert_eq!(space.commit(), Err(said));
    }
}

#[test]
fn a_commit_with_no_answer_is_said_in_the_language_of_the_words() {
    let english = "There was no answer from the database, so this may have been saved. \
                   Check before trying again. (connection closed)";
    let portuguese = "O banco de dados não respondeu, e isto pode ter sido gravado. \
                      Confira antes de tentar de novo. (connection closed)";
    for (words, said) in [(SqlWords::default(), english), (SqlWords::pt_br(), portuguese)] {
        let (mut space, _) = waiting("COMMIT", no_answer(), words);
        assert_eq!(space.commit(), Err(SpaceError::Unknown(said.to_owned())));
    }
}

#[test]
fn a_migration_with_no_answer_says_it_may_have_run() {
    let scripted = Scripted { asked: Asked::default(), fails: ("COMMIT", no_answer()) };
    let ran = SqlDatabase::<Scripted>::builder(scripted).migration("trim", "UPDATE notes SET text = ''");
    let said = "the migration trim: no answer came back, so it may have happened: connection closed";
    assert_eq!(ran.unwrap_err(), ModelError(said.to_owned()));
}
