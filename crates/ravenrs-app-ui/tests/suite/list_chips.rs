//! The ways to see a generated list as chips above it, and the button on each row that opens its
//! record in the words of whom looks (#1110).
#![allow(clippy::expect_used, clippy::panic)]

use std::rc::Rc;

use ravenrs_app::{
    Application, EntityInfo, FieldInfo, FieldKind, Identity, MemoryDatabase, ObjectSpace, PermissionPolicy,
    Role, RoleMerge, SecuredObjectSpace, SecurityContext, SpaceMaker, UserDirectory, ViewVariant,
    security_entities,
};
use ravenrs_app_ui::{AppShell, Session, SystemModule};
use ravenrs_core::{AccessAction, Role as AccessRole, Toggled};
use ravenrs_style::Theme;
use ravenrs_widgets::Ui;

fn bill(chips: bool, open: bool) -> EntityInfo {
    let bill = EntityInfo::new("Bill")
        .caption("Bills")
        .navigation("Money")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).default_property())
        .field(FieldInfo::new("status", FieldKind::Text))
        .variant(ViewVariant::new("all", "All bills"))
        .variant(ViewVariant::new("open", "Open").filter("[status] = 'open'"))
        .variant(ViewVariant::new("paid", "Paid").filter("[status] = 'paid'"));
    let bill = if chips { bill.variant_chips() } else { bill };
    if open { bill.open_caption("Open bill", "See bill") } else { bill }
}

fn database(entity: &EntityInfo) -> MemoryDatabase {
    let mut all = vec![entity.clone()];
    all.extend(security_entities());
    let database = MemoryDatabase::new(all).expect("valid");
    let mut space = database.space();
    for (id, name, status) in [(1.0, "Rent", "open"), (2.0, "Power", "paid")] {
        let mut record = space.new_object("Bill").expect("known");
        record.set("id", id);
        record.set("name", name);
        record.set("status", status);
        space.save(record).expect("waits");
    }
    space.commit().expect("keeps");
    database
}

struct World {
    ui: Ui,
    session: Session,
}

fn world(entity: EntityInfo, role: Option<Role>) -> World {
    let database = database(&entity);
    let mut application = Application::builder("Test")
        .module(SystemModule::new())
        .entity(entity.clone())
        .build()
        .expect("valid");
    let shell = match role {
        None => AppShell::new(application, move || database.space()),
        Some(role) => {
            let raw = database.clone();
            let maker: SpaceMaker = Rc::new(move || Box::new(raw.space()) as Box<dyn ObjectSpace>);
            let mut all = vec![entity];
            all.extend(security_entities());
            let context = Rc::new(SecurityContext::new(
                Identity::new("bia", "bia", vec![role]),
                UserDirectory::new(maker, Vec::new()).expect("roles"),
                all,
                RoleMerge::AnyRole,
            ));
            application.set_security(context.clone());
            AppShell::new(application, move || {
                SecuredObjectSpace::new(Box::new(database.space()), context.clone())
            })
        }
    };
    let session = shell.session();
    let mut world = World { ui: Ui::new(shell, Theme::raven_dark()), session };
    world.session.open_view("Bill_ListView");
    world.settle();
    world
}

impl World {
    fn settle(&mut self) {
        for _ in 0..4 {
            self.ui.update();
        }
    }

    /// Every button, by what it is called, and whether it is a toggle and on.
    fn buttons(&mut self) -> Vec<(u64, String, Option<bool>)> {
        self.settle();
        self.ui
            .access_tree()
            .nodes
            .iter()
            .filter(|node| node.role == AccessRole::Button)
            .filter_map(|node| {
                let toggled = node.toggled.map(|state| state == Toggled::True);
                Some((node.id, node.name.clone()?, toggled))
            })
            .collect()
    }

    /// The buttons that toggle, by name and whether each is on.
    fn chips(&mut self) -> Vec<(u64, String, bool)> {
        self.buttons().into_iter().filter_map(|(id, name, on)| Some((id, name, on?))).collect()
    }

    fn says(&mut self, text: &str) -> bool {
        self.settle();
        self.ui.access_tree().nodes.iter().any(|node| node.name.as_deref() == Some(text))
    }

    fn click(&mut self, id: u64) {
        self.ui.perform_action(id, AccessAction::Click);
        self.settle();
    }
}

#[test]
fn the_ways_to_see_a_list_are_chips_in_the_order_of_the_model_and_one_picks_another() {
    let mut world = world(bill(true, false), None);
    let chips = world.chips();
    let names: Vec<&str> = chips.iter().map(|(_, name, _)| name.as_str()).collect();
    assert_eq!(names, ["All bills", "Open", "Paid"], "{chips:?}");
    assert_eq!(
        chips.iter().filter(|(.., on)| *on).map(|(_, name, _)| name.as_str()).collect::<Vec<_>>(),
        ["All bills"]
    );
    assert!(world.says("Rent") && world.says("Power"), "all bills show first");
    let paid = chips.iter().find(|(_, name, _)| name == "Paid").map(|(id, ..)| *id).expect("there");
    world.click(paid);
    assert!(world.says("Power") && !world.says("Rent"), "the chip picks the way to see the list");
    let on: Vec<String> = world.chips().into_iter().filter(|(.., on)| *on).map(|(_, name, _)| name).collect();
    assert_eq!(on, ["Paid"]);
    let model = world.session.model();
    let kept = model.at(&["Views", "Bill_ListView"]).and_then(|node| node.text("CurrentVariants"));
    assert_eq!(kept, Some("paid"), "picked as the menu picks it");
}

#[test]
fn a_way_with_no_records_shows_the_empty_list_and_its_report_has_no_rows() {
    let entity = bill(true, false)
        .variant(ViewVariant::new("cancelled", "Cancelled").filter("[status] = 'cancelled'"))
        .empty_hint("Cadastre a primeira conta.");
    let mut world = world(entity, None);
    let rows = |world: &mut World| {
        let view = world.session.frame().view().expect("a view");
        world.session.list_table(&view).map(|table| table.rows.len())
    };
    let chip = |world: &mut World, name: &str| {
        world.chips().into_iter().find(|(_, found, _)| found == name).map(|(id, ..)| id).expect("there")
    };
    let open = chip(&mut world, "Open");
    world.click(open);
    assert_eq!(rows(&mut world), Some(1), "Rent is open");
    let cancelled = chip(&mut world, "Cancelled");
    world.click(cancelled);
    assert!(world.says("Cadastre a primeira conta."), "the empty list, with the next step");
    assert!(!world.chips().is_empty(), "the chips stay, to go back to another way");
    assert_eq!(rows(&mut world), Some(0), "the report of the list keeps the rows of before");
}

#[test]
fn with_chips_the_menu_does_not_offer_the_same_choice_again() {
    let mut with = world(bill(true, false), None);
    with.settle();
    let menu = with.session.frame().action("ViewVariants").expect("the action");
    assert!(!menu.is_active(), "the menu is still there beside the chips");
    let mut without = world(bill(false, false), None);
    assert!(without.chips().is_empty(), "chips with no one asking for them");
    let menu = without.session.frame().action("ViewVariants").expect("the action");
    assert!(menu.is_active(), "with no chips the menu stays");
}

#[test]
fn one_way_to_see_a_list_is_no_choice_at_all() {
    let entity = EntityInfo::new("Bill")
        .caption("Bills")
        .navigation("Money")
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).default_property())
        .variant(ViewVariant::new("all", "All bills"))
        .variant_chips();
    let mut world = world(entity, None);
    assert!(world.chips().is_empty(), "a chip for the only way");
}

#[test]
fn the_open_button_says_its_words_and_the_record_and_opens_it() {
    let mut world = world(bill(false, true), None);
    let buttons = world.buttons();
    let rent = buttons.iter().find(|(_, name, _)| name == "Open bill Rent").map(|(id, ..)| *id);
    let rent = rent.unwrap_or_else(|| panic!("no button to open Rent: {buttons:?}"));
    assert!(buttons.iter().any(|(_, name, _)| name == "Open bill Power"), "one a row");
    world.click(rent);
    let shown = world.session.frame().view().map(|view| view.id);
    assert_eq!(shown.as_deref(), Some("Bill_DetailView"), "the button opens the record");
}

#[test]
fn a_row_is_called_by_its_name_even_when_no_column_shows_the_name() {
    let mut entity = bill(false, true);
    if let Some(name) = entity.fields.iter_mut().find(|f| f.name == "name") {
        name.in_list = false;
    }
    let mut world = world(entity, None);
    let buttons = world.buttons();
    assert!(buttons.iter().any(|(_, name, _)| name == "Open bill Rent"), "{buttons:?}");
    assert!(!buttons.iter().any(|(_, name, _)| name == "Open bill 1"), "called by its key: {buttons:?}");
    let view = world.session.frame().view().expect("a view");
    let table = world.session.list_table(&view).expect("a table");
    let titles: Vec<&str> = table.columns.iter().map(|c| c.title.as_str()).collect();
    assert!(!titles.contains(&"Name"), "the name is not a column: {titles:?}");
}

#[test]
fn whoever_may_only_read_sees_the_words_for_reading() {
    let mut world = world(bill(false, true), Some(Role::new("r").policy(PermissionPolicy::ReadOnlyAll)));
    let buttons = world.buttons();
    assert!(buttons.iter().any(|(_, name, _)| name == "See bill Rent"), "{buttons:?}");
    assert!(
        !buttons.iter().any(|(_, name, _)| name.starts_with("Open bill")),
        "a reader is told to change it"
    );
}

#[test]
fn with_no_words_the_rows_get_no_button() {
    let mut world = world(bill(false, false), None);
    assert!(!world.buttons().iter().any(|(_, name, _)| name.starts_with("Open bill")));
}
