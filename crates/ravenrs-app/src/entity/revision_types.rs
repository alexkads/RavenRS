//! The revision of an aggregate: an owner with a [row version](crate::FieldInfo::row_version)
//! and [aggregated](crate::FieldInfo::aggregated) collections moves one version on whenever a
//! record of them changes, so the owner's version says whether anything in the whole changed.
//!
//! Whoever works on a picture of the whole (a schedule worked out from the tasks, the calendars
//! and the links of a project) reads the owner with it, and keeps the result with the owner as it
//! was read: if anyone changed any part since, the owner moved on, and the commit is refused with
//! [`SpaceError::Outdated`] of the owner instead of writing over that change.
//!
//! ```
//! use ravenrs_app::{EntityInfo, FieldInfo, FieldKind, MemoryDatabase, ObjectSpace, Query, SpaceError};
//!
//! let project = EntityInfo::new("Project")
//!     .field(FieldInfo::new("id", FieldKind::Integer).key())
//!     .field(FieldInfo::new("version", FieldKind::Integer).row_version())
//!     .field(FieldInfo::new("tasks", FieldKind::Collection("Task".into())).aggregated());
//! let task = EntityInfo::new("Task")
//!     .field(FieldInfo::new("id", FieldKind::Integer).key())
//!     .field(FieldInfo::new("project", FieldKind::Reference("Project".into())))
//!     .field(FieldInfo::new("days", FieldKind::Integer));
//! let db = MemoryDatabase::new(vec![project, task]).unwrap();
//! let mut space = db.space();
//! let owner = space.new_object("Project").unwrap();
//! let key = owner.get("id");
//! space.save(owner).unwrap();
//! let mut one = space.new_object("Task").unwrap();
//! one.set("project", key.clone());
//! space.save(one).unwrap();
//! space.commit().unwrap();
//!
//! // A picture of the whole, read with the owner.
//! let mut planner = db.space();
//! let read = planner.find("Project", &key).unwrap().unwrap();
//! let mut task = planner.query("Task", &Query::all()).unwrap().remove(0);
//!
//! // Someone else changes a part of it meanwhile, which moves the owner on.
//! let mut other = db.space();
//! let mut theirs = other.query("Task", &Query::all()).unwrap().remove(0);
//! theirs.set("days", 3.0);
//! other.save(theirs).unwrap();
//! other.commit().unwrap();
//!
//! // What was worked out over the old picture is refused, by the owner.
//! task.set("days", 5.0);
//! planner.save(task).unwrap();
//! planner.save(read).unwrap();
//! assert!(matches!(planner.commit(), Err(SpaceError::Outdated { entity, read: 1, stored: Some(2), .. }) if entity == "Project"));
//! ```

use std::collections::BTreeSet;

use crate::space::{key_of, key_text};
use crate::{Change, EntityInfo, FieldInfo, FieldKind, Object, SpaceError, StoredLookup};

/// The entity of a collection's records and their field that holds the owner's key: the one the
/// collection names, or else the first that points to the owner.
pub fn back_reference(
    entities: &[EntityInfo],
    owner: &EntityInfo,
    field: &FieldInfo,
) -> Option<(EntityInfo, String)> {
    let FieldKind::Collection(target) = &field.kind else { return None };
    let child = entities.iter().find(|entity| entity.name == *target)?.clone();
    let back = field.back_reference.clone().or_else(|| {
        child
            .fields
            .iter()
            .find(|other| matches!(&other.kind, FieldKind::Reference(to) if *to == owner.name))
            .map(|other| other.name.clone())
    })?;
    Some((child, back))
}

#[cfg_attr(feature = "live", ravenrs_live::expose(part = "part1"))]
impl EntityInfo {
    /// Whether this entity keeps the revision of an aggregate: a row version and an aggregated
    /// collection. Kept as it was read, such a record is a check of the whole, not a no-op.
    pub(crate) fn keeps_a_revision(&self) -> bool {
        self.row_version_field().is_some() && self.fields.iter().any(|field| field.aggregated)
    }
}

/// The owners whose revision a record of `entity` moves, each with the field of the record that
/// holds its key.
fn owners_of<'a>(entities: &'a [EntityInfo], entity: &str) -> Vec<(&'a EntityInfo, String)> {
    entities
        .iter()
        .filter(|owner| owner.row_version_field().is_some())
        .flat_map(|owner| {
            owner
                .fields
                .iter()
                .filter(|field| field.aggregated)
                .filter_map(move |field| back_reference(entities, owner, field))
                .filter(|(child, _)| child.name == entity)
                .map(move |(_, back)| (owner, back))
        })
        .collect()
}

/// The owners of an aggregate that these changes move on, as storage has them now, each once:
/// the commit keeps each of them again, one version on, checked like any change. An owner that is
/// changed or deleted in the same commit is left out, as it moves on already, so working on the
/// whole and keeping the owner as it was read moves it on once. Owners of owners go too.
///
/// Whoever keeps records calls this with everything about to be committed and a way to read what
/// storage has now, and adds what comes back as changes to the commit.
pub fn revised_owners(
    entities: &[EntityInfo],
    changes: &[Change],
    stored: &mut StoredLookup<'_>,
) -> Result<Vec<Object>, SpaceError> {
    if !entities.iter().any(EntityInfo::keeps_a_revision) {
        return Ok(Vec::new());
    }
    let info = |name: &str| entities.iter().find(|entity| entity.name == name);
    let mut seen: BTreeSet<(String, String)> = changes
        .iter()
        .filter_map(|change| match change {
            Change::New(object) | Change::Updated(object) => {
                Some((object.entity().to_owned(), key_of(info(object.entity())?, object)?))
            }
            Change::Deleted { entity, key, .. } => Some((entity.clone(), key_text(key)?)),
        })
        .collect();
    // The records whose owners move: what is kept, and what it was, as it may have left an owner.
    let mut parts = Vec::new();
    for change in changes {
        let (name, written) = match change {
            Change::New(object) | Change::Updated(object) => (object.entity(), Some(object)),
            Change::Deleted { entity, .. } => (entity.as_str(), None),
        };
        let Some(entity) = info(name).filter(|entity| !owners_of(entities, &entity.name).is_empty()) else {
            continue;
        };
        parts.extend(written.cloned());
        let key = match change {
            Change::Deleted { key, .. } => key.clone(),
            Change::New(_) => continue,
            Change::Updated(object) => {
                entity.key_field().map(|field| object.get(&field.name)).unwrap_or_default()
            }
        };
        parts.extend(stored(entity, &key)?);
    }
    let mut owners = Vec::new();
    while let Some(part) = parts.pop() {
        for (owner, back) in owners_of(entities, part.entity()) {
            let key = part.get(&back);
            let Some(text) = key_text(&key) else { continue };
            if !seen.insert((owner.name.clone(), text)) {
                continue;
            }
            if let Some(found) = stored(owner, &key)? {
                parts.push(found.clone());
                owners.push(found);
            }
        }
    }
    Ok(owners)
}
