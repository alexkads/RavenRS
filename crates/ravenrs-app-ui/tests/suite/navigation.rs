//! What an application adds to its navigation: a brand at the top, counts beside items, and the
//! command palette on Cmd/Ctrl+K with the places this person can open.
#![allow(clippy::expect_used, clippy::panic)]

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ravenrs_app::{
    EntityInfo, FieldInfo, FieldKind, MemoryDatabase, MemorySettings, ObjectSpace, Query, SECURITY_ROLE,
    SECURITY_TYPE_PERMISSION, SECURITY_USER, SECURITY_USER_ROLE, SettingScope, SettingsStore,
    security_entities,
};
use ravenrs_app_ui::{App, NavigationCount, SecuredApp, Session};
use ravenrs_core::{AccessAction, AccessNode, Event, Key, Modifiers, Role, Size};
use ravenrs_style::Theme;
use ravenrs_widgets::{IconName, IconTile, Ui};

fn entity(name: &str, caption: &str, group: &str) -> EntityInfo {
    EntityInfo::new(name)
        .caption(caption)
        .navigation(group)
        .field(FieldInfo::new("id", FieldKind::Integer).key())
        .field(FieldInfo::new("name", FieldKind::Text).default_property())
}

fn lessons() -> EntityInfo {
    entity("Lesson", "Lessons", "School")
}

fn offerings() -> EntityInfo {
    entity("Offering", "Offerings", "Treasury")
}

struct World {
    ui: Ui,
}

impl World {
    fn over(view: ravenrs_widgets::AnyView) -> Self {
        let mut theme = Theme::raven_dark();
        theme.interaction.reduced_motion = true;
        let mut ui = Ui::new(view, theme);
        ui.set_viewport(Size::new(1200.0, 800.0), 1.0);
        let mut world = Self { ui };
        world.settle();
        world
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.ui.update();
        }
    }

    fn nodes(&mut self) -> Vec<AccessNode> {
        self.settle();
        self.ui.access_tree().nodes
    }

    fn named(&mut self, name: &str) -> Option<AccessNode> {
        self.nodes().into_iter().find(|n| n.name.as_deref() == Some(name))
    }

    fn key(&mut self, key: Key, command: bool) {
        let modifiers = Modifiers { meta: command, ..Modifiers::default() };
        self.ui.handle_event(&Event::KeyDown { key, modifiers });
        self.settle();
    }

    fn type_text(&mut self, text: &str) {
        for character in text.chars() {
            self.key(Key::Character(character.to_string()), false);
        }
    }

    fn press(&mut self, name: &str) {
        let id = self.nodes().into_iter().find(|n| n.role == Role::Button && n.name.as_deref() == Some(name));
        let id = id.unwrap_or_else(|| panic!("no button {name}")).id;
        self.ui.perform_action(id, AccessAction::Click);
        self.settle();
    }
}

fn church(count: Rc<Cell<usize>>, seen: Rc<RefCell<Option<Session>>>) -> World {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Comunhão")
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .brand(IconTile::new(IconName::Star))
        .brand_subtitle("Central Church")
        .navigation_count("Lesson", move |_| {
            let open = count.get();
            (open > 0).then(|| {
                NavigationCount::new(open.to_string()).spoken(format!("{open} with attendance to take"))
            })
        })
        .with_session(move |session| *seen.borrow_mut() = Some(session.clone()))
        .build()
        .expect("it puts together");
    World::over(view)
}

#[test]
fn the_brand_is_at_the_top_and_keeps_its_name_when_reduced_to_icons() {
    let mut world = church(Rc::new(Cell::new(0)), Rc::default());
    let title = world.named("Comunhão").expect("the title beside the mark");
    let subtitle = world.named("Central Church").expect("the line under it");
    let first = world.named("Lessons").expect("the navigation");
    assert!(title.bounds.y() < first.bounds.y() && subtitle.bounds.y() < first.bounds.y(), "at the top");
    world.key(Key::Character("b".into()), true);
    let mark = world.named("Comunhão").expect("still named");
    assert_eq!(mark.role, Role::Image, "reduced to the mark");
    assert_eq!(mark.description.as_deref(), Some("Central Church"));
    assert!(world.named("Lessons").is_some_and(|n| n.bounds.width() <= 48.0), "the sidebar is reduced");
}

#[test]
fn a_count_shows_beside_its_item_says_its_words_and_follows_the_records() {
    let (count, seen) = (Rc::new(Cell::new(1)), Rc::new(RefCell::new(None)));
    let mut world = church(count.clone(), seen.clone());
    let lessons = world.named("Lessons").expect("the item");
    assert_eq!(lessons.description.as_deref(), Some("1 with attendance to take"));
    assert!(world.named("Offerings").and_then(|n| n.description).is_none(), "only where one is asked for");

    count.set(3);
    seen.borrow().as_ref().expect("opened").records_changed();
    assert_eq!(
        world.named("Lessons").and_then(|n| n.description).as_deref(),
        Some("3 with attendance to take")
    );
    count.set(0);
    seen.borrow().as_ref().expect("opened").records_changed();
    assert!(world.named("Lessons").and_then(|n| n.description).is_none(), "none goes away");
}

#[test]
fn command_k_opens_the_places_to_go_and_enter_goes_there() {
    let seen = Rc::new(RefCell::new(None));
    let mut world = church(Rc::new(Cell::new(0)), seen.clone());
    assert!(
        world
            .nodes()
            .iter()
            .all(|n| n.role != Role::TextInput || n.name.as_deref() != Some("Search commands"))
    );
    world.key(Key::Character("k".into()), true);
    let field = world.nodes().into_iter().find(|n| n.role == Role::TextInput);
    assert!(field.is_some(), "the palette opened with its search");
    world.type_text("offe");
    world.key(Key::Enter, false);
    let session = seen.borrow().clone().expect("opened");
    let view = session.frame().view();
    assert_eq!(view.as_ref().and_then(|v| v.entity.clone()).as_deref(), Some("Offering"));
}

#[test]
fn the_palette_offers_only_what_the_person_can_open() {
    let mut all = security_entities();
    all.extend([lessons(), offerings()]);
    let database = MemoryDatabase::new(all).expect("valid");
    let mut space = database.space();
    let mut role = space.new_object(SECURITY_ROLE).expect("role");
    role.set("name", "Teachers");
    role.set("policy", "read_only_all");
    let role_key = role.get("id");
    space.save(role).expect("saved");
    let mut denied = space.new_object(SECURITY_TYPE_PERMISSION).expect("permission");
    denied.set("role_id", role_key.clone());
    denied.set("target_entity", "Offering");
    denied.set("can_read", "deny");
    space.save(denied).expect("saved");
    let mut user = space.new_object(SECURITY_USER).expect("user");
    user.set("name", "bia");
    user.set("must_change_password", false);
    user.set("password_hash", ravenrs_app::hash_password("bia's password").expect("hashed"));
    let user_key = user.get("id");
    space.save(user).expect("saved");
    let mut link = space.new_object(SECURITY_USER_ROLE).expect("link");
    link.set("user_id", user_key);
    link.set("role_id", role_key);
    space.save(link).expect("saved");
    space.commit().expect("committed");
    assert_eq!(database.space().query(SECURITY_USER, &Query::all()).expect("reads").len(), 1);

    let (source, seen) = (database.clone(), Rc::new(RefCell::new(None::<Session>)));
    let keep = seen.clone();
    let app = SecuredApp::new(
        "Comunhão",
        move || source.space(),
        move |_| {
            let keep = keep.clone();
            App::new("Comunhão")
                .entity_info(lessons())
                .entity_info(offerings())
                .with_session(move |session| *keep.borrow_mut() = Some(session.clone()))
        },
    )
    .demo_credentials("bia", "bia's password");
    let mut world = World::over(app.build().expect("valid"));
    world.press("Sign in");
    let opened = |world: &mut World, typed: &str| {
        world.key(Key::Character("k".into()), true);
        world.type_text(typed);
        world.key(Key::Enter, false);
        let session = seen.borrow().clone().expect("signed in");
        let view = session.frame().view();
        view.as_ref().and_then(|v| v.entity.clone())
    };
    assert_eq!(opened(&mut world, "less").as_deref(), Some("Lesson"));
    assert_eq!(
        opened(&mut world, "offe").as_deref(),
        Some("Lesson"),
        "a place they cannot read is not offered"
    );
}

#[test]
fn a_counter_has_no_palette_of_places_so_an_outer_application_keeps_command_k() {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Caixa")
        .counter()
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .build()
        .expect("it puts together");
    let mut world = World::over(view);
    world.key(Key::Character("k".into()), true);
    assert!(
        world.nodes().iter().all(|n| n.name.as_deref() != Some("Search commands")),
        "no palette: a counter goes elsewhere through its actions"
    );
}

fn with_menu(compact: bool, search: bool, collapse: bool) -> World {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Comunhão")
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .compact_navigation(compact)
        .navigation_search(search)
        .navigation_collapse(collapse)
        .build()
        .expect("it puts together");
    World::over(view)
}

#[test]
fn the_menu_options_are_off_unless_the_application_asks() {
    let mut world = with_menu(false, false, false);
    assert!(world.named("Search commands").is_none());
    assert!(world.named("Collapse menu").is_none());
    let tall = world.named("Lessons").expect("the item").bounds.height();
    let mut compact = with_menu(true, false, false);
    let short = compact.named("Lessons").expect("the item").bounds.height();
    assert!(short < tall, "compact items are shorter: {short} against {tall}");
}

#[test]
fn search_opens_the_commands_and_collapse_folds_the_menu_and_says_so() {
    let mut world = with_menu(true, true, true);
    let nodes = world.nodes();
    let search = nodes.iter().position(|n| n.name.as_deref() == Some("Search commands")).expect("the search");
    let lessons = nodes.iter().position(|n| n.name.as_deref() == Some("Lessons")).expect("the item");
    assert!(search < lessons, "the search comes first");
    world.press("Search commands");
    assert!(world.nodes().iter().any(|n| n.role == Role::TextInput), "the palette opened");
    world.key(Key::Escape, false);

    world.press("Collapse menu");
    assert!(world.named("Lessons").is_some_and(|n| n.bounds.width() <= 48.0), "folded to its icons");
    assert!(world.named("Open menu").is_some(), "and it says how to open it again");
    world.key(Key::Character("b".into()), true);
    assert!(world.named("Collapse menu").is_some(), "⌘B opens it again");
}

#[test]
fn a_count_with_a_tone_shows_as_a_badge() {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Comunhão")
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .navigation_count("Offering", |_| Some(NavigationCount::new("2").tone(ravenrs_widgets::Tone::Danger)))
        .build()
        .expect("it puts together");
    let mut world = World::over(view);
    let offerings = world.named("Offerings").expect("the item");
    assert_eq!(offerings.description.as_deref(), Some("2"), "screen readers hear the count");
}

fn in_sections() -> World {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Comunhão")
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .navigation_section("School", "Church")
        .navigation_section("Treasury", "Church")
        .build()
        .expect("it puts together");
    World::over(view)
}

#[test]
fn groups_in_a_section_are_items_with_submenus_under_one_title() {
    let mut world = in_sections();
    let nodes = world.nodes();
    let titles = nodes.iter().filter(|n| n.name.as_deref() == Some("CHURCH")).count();
    assert_eq!(titles, 1, "the groups of one section share its title");
    assert!(world.named("School").is_some_and(|n| n.role == Role::Button), "the group is an item");
    assert!(world.named("Treasury").is_some_and(|n| n.role == Role::Button), "and so is the other");
    assert!(world.named("Lessons").is_some(), "the submenu of the screen showing is open");
    assert!(world.named("Offerings").is_none(), "the other one is folded");
    assert_eq!(world.named("Treasury").and_then(|n| n.expanded), Some(false), "and says so");

    world.press("Treasury");
    assert_eq!(world.named("Treasury").and_then(|n| n.expanded), Some(true), "a click unfolds it");
    world.press("Offerings");
    assert!(world.named("Offerings").is_some_and(|n| n.selected == Some(true)), "its item opens the screen");
    world.press("Treasury");
    let item = |n: &AccessNode| n.role == Role::Button && n.name.as_deref() == Some("Offerings");
    assert!(!world.nodes().iter().any(item), "and a second click folds it, the screen staying open");
    assert!(world.named("Offerings").is_some_and(|n| n.role == Role::Heading));
}

#[test]
fn a_group_in_no_section_keeps_its_own_title() {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Comunhão")
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .navigation_section("Treasury", "Church")
        .build()
        .expect("it puts together");
    let mut world = World::over(view);
    assert!(world.named("School").is_none(), "not an item");
    assert!(world.named("SCHOOL").is_some_and(|n| n.role == Role::Label), "but a title");
    assert!(world.named("Lessons").is_some(), "with its items shown");
    assert!(world.named("CHURCH").is_some(), "the section of the other group");
    assert!(world.named("Treasury").is_some_and(|n| n.role == Role::Button), "over it as an item");
}

#[test]
fn an_application_inside_another_leaves_it_the_keys_of_the_window() {
    let shown = |inside: bool| {
        let database = MemoryDatabase::new(vec![lessons()]).expect("valid");
        let view = App::new("Comunhão")
            .entity_info(lessons())
            .storage(move || database.space())
            .inside_another(inside)
            .build()
            .expect("it puts together");
        let mut world = World::over(view);
        let keys: Vec<String> = world.ui.shortcuts().iter().map(|keys| keys.label()).collect();
        (keys, world.named("Lessons").is_some())
    };
    // ⌘K and ⌘B on a Mac, Ctrl+K and Ctrl+B elsewhere.
    let window = |k: &String| ["⌘K", "⌘B", "Ctrl+K", "Ctrl+B"].contains(&k.as_str());
    let (own, _) = shown(false);
    assert_eq!(own.iter().filter(|k| window(k)).count(), 2, "its own window: {own:?}");
    let (inside, navigation) = shown(true);
    assert!(!inside.iter().any(window), "the outer window keeps them: {inside:?}");
    assert!(navigation, "and the navigation is the same");
}

#[test]
fn an_application_inside_another_leaves_it_the_theme_of_the_window() {
    let light = Theme::raven_light();
    let is_light = |inside: bool, kept: bool| {
        let database = MemoryDatabase::new(vec![lessons()]).expect("valid");
        let settings = MemorySettings::default();
        if kept {
            settings.set(&SettingScope::Global, "theme", &light.to_tokens_json()).expect("kept");
        }
        let app = App::new("Comunhão")
            .entity_info(lessons())
            .storage(move || database.space())
            .settings(settings)
            .inside_another(inside);
        let app = if kept { app } else { app.themes([light]) };
        let world = World::over(app.build().expect("it puts together"));
        world.ui.theme().palette == light.palette
    };
    for kept in [false, true] {
        assert!(is_light(false, kept), "its own window takes the theme (kept: {kept})");
        assert!(!is_light(true, kept), "the outer window stays dark (kept: {kept})");
    }
}

#[test]
fn a_count_with_a_tone_is_heard_in_its_own_words() {
    let database = MemoryDatabase::new(vec![lessons(), offerings()]).expect("valid");
    let view = App::new("Comunhão")
        .entity_info(lessons())
        .entity_info(offerings())
        .storage(move || database.space())
        .navigation_count("Offering", |_| {
            Some(NavigationCount::new("2").tone(ravenrs_widgets::Tone::Danger).spoken("2 overdue offerings"))
        })
        .build()
        .expect("it puts together");
    let mut world = World::over(view);
    let offerings = world.named("Offerings").expect("the item");
    assert_eq!(
        offerings.description.as_deref(),
        Some("2 overdue offerings"),
        "the words, not the bare number"
    );
}
