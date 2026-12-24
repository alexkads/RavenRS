//! An approved period keeps its document with the hash and freezes its records (#855).
#![allow(clippy::expect_used)]

use std::cell::RefCell;
use std::collections::BTreeMap;

use ravenrs_app::{
    AttachmentStore, Change, ClosingError, EntityInfo, FieldInfo, FieldKind, MemoryAttachmentStore,
    MemoryDatabase, MemoryObjectSpace, Object, ObjectSpace, PeriodClosing, Query, SpaceError, SpaceWatcher,
    Value, approve, archived_document, closing_digest, closing_versions, reopen,
};

fn term() -> EntityInfo {
    EntityInfo::new("Term")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .period_closing(PeriodClosing::new("TermClosing").freezes("Lesson", "[term_id]").reopen_reason(10))
}

fn lesson() -> EntityInfo {
    EntityInfo::new("Lesson")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("term_id", FieldKind::Reference("Term".into())))
}

fn approved() -> (MemoryDatabase, MemoryAttachmentStore, Value, Value) {
    let database = MemoryDatabase::new(vec![term(), lesson()]).expect("a valid model");
    let files = MemoryAttachmentStore::default();
    let mut space = database.space();
    let record = space.new_object("Term").expect("the entity");
    let key = record.get("id");
    space.insert(record).expect("a term");
    space.commit().expect("kept");
    let version = approve(&mut space, &files, "Term", &key, b"o documento final", "ana").expect("approved");
    (database, files, key, version.get("id"))
}

#[test]
fn the_versions_entity_comes_with_the_model() {
    let (database, _, key, _) = approved();
    let space = database.space();
    let versions = closing_versions(&space, "Term", &key).expect("read");
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].text("digest"), closing_digest(b"o documento final"));
    assert_eq!(versions[0].text("status"), "current");
}

/// Files anyone can change underneath, as a disk or a bucket can.
#[derive(Default)]
struct Disk(RefCell<BTreeMap<String, Vec<u8>>>);

impl AttachmentStore for Disk {
    fn put(&self, name: &str, bytes: &[u8]) -> Result<String, String> {
        self.0.borrow_mut().insert(name.to_owned(), bytes.to_vec());
        Ok(name.to_owned())
    }
    fn get(&self, key: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.borrow().get(key).cloned())
    }
    fn remove(&self, key: &str) -> Result<(), String> {
        self.0.borrow_mut().remove(key);
        Ok(())
    }
}

#[test]
fn the_document_is_given_only_while_it_matches_its_hash() {
    let database = MemoryDatabase::new(vec![term(), lesson()]).expect("a valid model");
    let disk = Disk::default();
    let mut space = database.space();
    let mut record = space.new_object("Term").expect("the entity");
    let key = record.get("id");
    record.set("id", key.clone());
    space.insert(record).expect("a term");
    space.commit().expect("kept");
    let version = approve(&mut space, &disk, "Term", &key, b"o documento final", "ana").expect("approved");
    let id = version.get("id");
    assert_eq!(archived_document(&space, &disk, "TermClosing", &id).expect("given"), b"o documento final");

    let document = version.text("document");
    disk.0.borrow_mut().get_mut(&document).expect("kept")[0] ^= 1;
    assert_eq!(archived_document(&space, &disk, "TermClosing", &id), Err(ClosingError::Tampered));
}

/// Records in memory whose next commit ends with this error, after keeping what waits or not: an
/// answer that is lost comes with either.
struct Answering {
    space: MemoryObjectSpace,
    next: Option<(bool, SpaceError)>,
}

impl ObjectSpace for Answering {
    fn entities(&self) -> Vec<EntityInfo> {
        self.space.entities()
    }
    fn query(&self, entity: &str, query: &Query) -> Result<Vec<Object>, SpaceError> {
        self.space.query(entity, query)
    }
    fn find(&self, entity: &str, key: &Value) -> Result<Option<Object>, SpaceError> {
        self.space.find(entity, key)
    }
    fn new_object(&mut self, entity: &str) -> Result<Object, SpaceError> {
        self.space.new_object(entity)
    }
    fn save(&mut self, object: Object) -> Result<(), SpaceError> {
        self.space.save(object)
    }
    fn insert(&mut self, object: Object) -> Result<(), SpaceError> {
        self.space.insert(object)
    }
    fn delete(&mut self, entity: &str, key: &Value) -> Result<(), SpaceError> {
        self.space.delete(entity, key)
    }
    fn delete_read(&mut self, object: &Object) -> Result<(), SpaceError> {
        self.space.delete_read(object)
    }
    fn changes(&self) -> Vec<Change> {
        self.space.changes()
    }
    fn commit(&mut self) -> Result<(), SpaceError> {
        let Some((kept, error)) = self.next.take() else { return self.space.commit() };
        if kept {
            self.space.commit()?;
        }
        Err(error)
    }
    fn rollback(&mut self) {
        self.space.rollback();
    }
    fn on_event(&mut self, watcher: SpaceWatcher) {
        self.space.on_event(watcher);
    }
}

/// A term, with its key, whose approval ends with this error, kept or not.
fn term_answering(kept: bool, error: SpaceError) -> (Answering, Value) {
    let database = MemoryDatabase::new(vec![term(), lesson()]).expect("a valid model");
    let mut space = database.space();
    let record = space.new_object("Term").expect("the entity");
    let key = record.get("id");
    space.insert(record).expect("a term");
    space.commit().expect("kept");
    (Answering { space, next: Some((kept, error)) }, key)
}

/// The document of every version of the term, each checked against its hash.
fn documents(space: &Answering, disk: &Disk, key: &Value) -> Vec<Vec<u8>> {
    let versions = closing_versions(space, "Term", key).expect("read");
    let given = |version: &Object| archived_document(space, disk, "TermClosing", &version.get("id"));
    versions.iter().map(|version| given(version).expect("given")).collect()
}

#[test]
fn a_commit_with_no_answer_leaves_the_document_it_may_have_kept() {
    let document = b"o documento final";
    for kept in [true, false] {
        let lost = SpaceError::Unknown("no answer".to_owned());
        let (mut space, key) = term_answering(kept, lost.clone());
        let disk = Disk::default();
        let said = approve(&mut space, &disk, "Term", &key, document, "ana");
        assert_eq!(said, Err(ClosingError::Space(lost)));
        assert_eq!(disk.0.borrow().len(), 1, "nobody can tell yet whether a version points to it");
        let expected = if kept { vec![document.to_vec()] } else { Vec::new() };
        assert_eq!(documents(&space, &disk, &key), expected);
    }
}

#[test]
fn a_commit_that_surely_failed_takes_the_document_with_it() {
    let why = || "it failed".to_owned();
    for failed in [SpaceError::Storage(why()), SpaceError::Refused(why()), SpaceError::Temporary(why())] {
        let (mut space, key) = term_answering(false, failed.clone());
        let disk = Disk::default();
        let said = approve(&mut space, &disk, "Term", &key, b"o documento final", "ana");
        assert_eq!(said, Err(ClosingError::Space(failed)));
        assert!(disk.0.borrow().is_empty(), "no version points to it");
    }
}

#[test]
fn approving_again_what_was_kept_after_all_asks_to_reopen_it_and_both_documents_stay() {
    let (mut space, key) = term_answering(true, SpaceError::Unknown("no answer".to_owned()));
    let disk = Disk::default();
    approve(&mut space, &disk, "Term", &key, b"o primeiro", "ana").expect_err("no answer");

    let refused = approve(&mut space, &disk, "Term", &key, b"o segundo", "ana");
    assert!(matches!(refused, Err(ClosingError::Space(SpaceError::Refused(_)))), "{refused:?}");
    reopen(&mut space, "Term", &key, "aprovado sem resposta").expect("reopened");
    approve(&mut space, &disk, "Term", &key, b"o segundo", "ana").expect("approved");

    assert_eq!(documents(&space, &disk, &key), [b"o primeiro".to_vec(), b"o segundo".to_vec()]);
}

#[test]
fn approving_again_what_was_not_kept_goes_well() {
    let (mut space, key) = term_answering(false, SpaceError::Unknown("no answer".to_owned()));
    let disk = Disk::default();
    approve(&mut space, &disk, "Term", &key, b"o primeiro", "ana").expect_err("no answer");
    approve(&mut space, &disk, "Term", &key, b"o segundo", "ana").expect("approved");
    assert_eq!(documents(&space, &disk, &key), [b"o segundo".to_vec()]);
}

#[test]
fn a_path_that_does_not_reach_the_period_is_refused() {
    let wrong = EntityInfo::new("Term")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .period_closing(PeriodClosing::new("TermClosing").freezes("Lesson", "[id]"));
    assert!(MemoryDatabase::new(vec![wrong, lesson()]).is_err());
    let unknown = EntityInfo::new("Term")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .period_closing(PeriodClosing::new("TermClosing").requires_none("Lesson", "[x] = 1"));
    assert!(unknown.check().is_err(), "a precondition over an entity it does not freeze");
}
