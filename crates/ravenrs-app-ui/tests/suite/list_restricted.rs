//! A column the person may not read says so in a generated list, and the list tells that role
//! what it does not see (#1112).
#![allow(clippy::expect_used, clippy::panic)]

use std::rc::Rc;

use ravenrs_app::{
    Access, Application, EntityInfo, FieldInfo, FieldKind, Identity, MemoryDatabase, ObjectSpace, Operation,
    PermissionPolicy, Role, RoleMerge, SecuredObjectSpace, SecurityContext, SpaceMaker, UserDirectory,
    security_entities,
};
use ravenrs_app_ui::{AppShell, Session, SystemModule};
use ravenrs_style::Theme;
use ravenrs_widgets::Ui;

const NOTICE: &str = "Seu perfil não vê o e-mail das pessoas.";

fn person(notice: bool) -> EntityInfo {
    let person = EntityInfo::new("Person")
        .caption("Pessoas")
        .navigation("Cadastros")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).caption("Nome").default_property())
        .field(FieldInfo::new("email", FieldKind::Text).caption("E-mail"));
    if notice { person.restricted_notice(NOTICE) } else { person }
}

/// Whoever reads everything but the e-mail.
fn no_email() -> Role {
    Role::new("r").policy(PermissionPolicy::ReadOnlyAll).member_permission(
        "Person",
        ["email"],
        None,
        [Operation::Read],
        Access::Deny,
    )
}

struct World {
    ui: Ui,
    session: Session,
}

fn world(entity: EntityInfo, role: Role) -> World {
    let mut all = vec![entity.clone()];
    all.extend(security_entities());
    let database = MemoryDatabase::new(all.clone()).expect("valid");
    let mut space = database.space();
    for (id, name, email) in [(1.0, "Ana", "ana@example.invalid"), (2.0, "Bia", "bia@example.invalid")] {
        let mut record = space.new_object("Person").expect("known");
        record.set("id", id);
        record.set("name", name);
        record.set("email", email);
        space.save(record).expect("waits");
    }
    space.commit().expect("keeps");
    let mut application =
        Application::builder("Test").module(SystemModule::new()).entity(entity).build().expect("valid");
    let raw = database.clone();
    let maker: SpaceMaker = Rc::new(move || Box::new(raw.space()) as Box<dyn ObjectSpace>);
    let context = Rc::new(SecurityContext::new(
        Identity::new("bia", "bia", vec![role]),
        UserDirectory::new(maker, Vec::new()).expect("roles"),
        all,
        RoleMerge::AnyRole,
    ));
    application.set_security(context.clone());
    let shell = AppShell::new(application, move || {
        SecuredObjectSpace::new(Box::new(database.space()), context.clone())
    });
    let session = shell.session();
    let mut world = World { ui: Ui::new(shell, Theme::raven_dark()), session };
    world.session.open_view("Person_ListView");
    world.settle();
    world
}

impl World {
    fn settle(&mut self) {
        for _ in 0..4 {
            self.ui.update();
        }
    }

    fn said(&mut self) -> Vec<String> {
        self.settle();
        self.ui.access_tree().nodes.iter().filter_map(|node| node.name.clone()).collect()
    }

    /// The texts of the list as its report and its export read it.
    fn table(&mut self) -> Vec<String> {
        self.settle();
        let view = self.session.frame().view().expect("a view");
        let rows = self.session.list_table(&view).expect("a table").rows;
        rows.into_iter()
            .flatten()
            .filter_map(|cell| match cell {
                ravenrs_widgets::grid::Value::Text(text) => Some(text),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn a_column_the_role_cannot_read_says_it_is_restricted_and_the_list_tells_why() {
    let mut world = world(person(true), no_email());
    let said = world.said();
    assert!(said.iter().any(|t| t == "Ana"), "{said:?}");
    assert_eq!(said.iter().filter(|t| *t == "Restricted to your role").count(), 2, "one a row: {said:?}");
    assert!(said.iter().any(|t| t == NOTICE), "the notice: {said:?}");
    assert!(!said.iter().any(|t| t.contains("example.invalid")), "the e-mail shows: {said:?}");
    let table = world.table();
    assert!(table.iter().all(|cell| !cell.contains("example.invalid")), "exported: {table:?}");
    assert!(table.iter().any(|cell| cell == "Restricted to your role"), "{table:?}");
}

#[test]
fn whoever_reads_every_column_sees_the_values_and_no_notice() {
    let mut world = world(person(true), Role::new("all").policy(PermissionPolicy::ReadOnlyAll));
    let said = world.said();
    assert!(said.iter().any(|t| t == "ana@example.invalid"), "{said:?}");
    assert!(!said.iter().any(|t| t == NOTICE || t == "Restricted to your role"), "{said:?}");
}

#[test]
fn with_no_notice_the_cell_still_says_it_is_restricted() {
    let mut world = world(person(false), no_email());
    let said = world.said();
    assert!(said.iter().any(|t| t == "Restricted to your role"), "{said:?}");
    assert!(!said.iter().any(|t| t == NOTICE), "{said:?}");
}
