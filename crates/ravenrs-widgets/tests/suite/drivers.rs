//! The test drivers of the grid, the diagram, the scheduler and the dock (#663, #665, #1245): they
//! act by keys and drags, as a person does, through `ravenrs-e2e`'s real events.
#![cfg(feature = "flow")]
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use ravenrs_core::{Point, Rect, Role, Size};
use ravenrs_e2e::{E2e, ErrorCode, Query};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;
use ravenrs_widgets_charts::testing::FlowCanvasDriver;
use ravenrs_widgets_dock::testing::DockDriver;
use ravenrs_widgets_grid::testing::DataGridDriver;
use ravenrs_widgets_scheduler::testing::SchedulerDriver;

fn people() -> DataGrid {
    let rows = [(40, "Bruno", 12.0), (41, "Ana", 80.0), (42, "Carla", 35.0), (43, "Diana", 5.0)]
        .into_iter()
        .map(|(id, name, amount)| vec![Value::from(id as f64), Value::from(name), Value::from(amount)])
        .collect();
    DataGrid::new(
        GridData::new(rows),
        vec![
            GridColumn::number("Id").width(80.0),
            GridColumn::text("Name").width(200.0).editable(),
            GridColumn::number("Amount").width(120.0),
        ],
    )
    .key_column(0)
    .filter_row(true)
    .toolbar(false)
    .height(400.0)
}

fn session(view: impl View + 'static) -> E2e {
    E2e::new(view, Theme::raven_light()).viewport(Size::new(900.0, 600.0), 1.0)
}

/// The keys of the rows as the grid shows them, top to bottom.
fn order(e2e: &E2e) -> Vec<String> {
    let mut rows: Vec<_> = e2e
        .tree()
        .nodes
        .iter()
        .filter_map(|n| n.test_id.as_deref()?.strip_prefix("row:").map(|k| (n.bounds.y(), k.to_owned())))
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|(_, k)| k).collect()
}

#[test]
fn a_cell_is_edited_by_the_rows_key_and_the_column() {
    let mut e2e = session(people());
    assert!(e2e.by_test_id("cell:42:Name").node().is_ok(), "{}", e2e.snapshot());
    DataGridDriver::new(&mut e2e).edit_cell("42", "Name", "Camila").unwrap();
    e2e.by_test_id("cell:42:Name").expect().to_have_name("Camila").unwrap();
    e2e.by_test_id("cell:41:Name").expect().to_have_name("Ana").unwrap();
    assert!(!e2e.snapshot().contains("Carla"), "{}", e2e.snapshot());
}

#[test]
fn a_cell_that_does_not_edit_is_refused() {
    let mut e2e = session(people());
    let refused = DataGridDriver::new(&mut e2e).edit_cell("42", "Amount", "1").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Disabled, "{refused}");
}

#[test]
fn sorting_clicks_the_header_until_the_order_is_the_one_asked() {
    let mut e2e = session(people());
    assert_eq!(order(&e2e), ["40", "41", "42", "43"]);
    let mut grid = DataGridDriver::new(&mut e2e);
    grid.sort_by("Amount", SortDirection::Descending).unwrap();
    assert_eq!(order(&e2e), ["41", "42", "40", "43"]);
    let mut grid = DataGridDriver::new(&mut e2e);
    // From descending, the way to ascending passes through no order.
    grid.sort_by("Amount", SortDirection::Ascending).unwrap();
    assert_eq!(order(&e2e), ["43", "40", "42", "41"]);
    DataGridDriver::new(&mut e2e).clear_sort("Amount").unwrap();
    assert_eq!(order(&e2e), ["40", "41", "42", "43"]);
}

#[test]
fn filtering_writes_in_the_columns_field() {
    let mut e2e = session(people());
    DataGridDriver::new(&mut e2e).filter("Name", "an").unwrap();
    assert_eq!(order(&e2e), ["41", "43"], "{}", e2e.snapshot());
    DataGridDriver::new(&mut e2e).filter("Name", "").unwrap();
    assert_eq!(order(&e2e).len(), 4);
}

fn diagram(quiet: bool) -> (FlowCanvas, State<FlowGraph>) {
    let graph = State::new(
        FlowGraph::new()
            .node(FlowNode::new("pedido", "step", "Pedido", 48.0, 48.0).port(FlowPort::output("out")))
            .node(FlowNode::new("aprovar", "step", "Aprovar", 408.0, 200.0).port(FlowPort::input("in"))),
    );
    let canvas = FlowCanvas::new(graph.binding())
        .view(State::new(FlowViewport::at(ravenrs_core::Point::new(0.0, 0.0), 1.0)).binding())
        .kind("step", FlowKind::new(IconName::Package, "Passo"))
        .ports_on_hover(quiet)
        .size(900.0, 600.0);
    (canvas, graph)
}

#[test]
fn two_nodes_are_joined_by_their_ports() {
    for quiet in [false, true] {
        let (canvas, graph) = diagram(quiet);
        let mut e2e = session(canvas);
        FlowCanvasDriver::new(&mut e2e).connect("pedido.out", "aprovar.in").unwrap();
        let edges = graph.get().edges;
        assert_eq!(edges.len(), 1, "quiet ports: {quiet}\n{}", e2e.snapshot());
        assert_eq!((edges[0].from.node.as_str(), edges[0].to.node.as_str()), ("pedido", "aprovar"));
    }
}

#[test]
fn a_port_that_is_not_there_fails_without_joining_anything() {
    let (canvas, graph) = diagram(false);
    let mut e2e = session(canvas);
    let missing = FlowCanvasDriver::new(&mut e2e).connect("pedido.out", "aprovar.nada").unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
    assert!(graph.get().edges.is_empty());
    let bad = FlowCanvasDriver::new(&mut e2e).connect("pedido", "aprovar.in").unwrap_err();
    assert!(bad.to_string().contains("node.port"), "{bad}");
    let _ = Query::test_id("x");
}

/// A plan whose events follow what the scheduler says changed, as an app keeps them.
struct Plan {
    events: State<Vec<SchedulerEvent>>,
    selected: State<Option<u64>>,
}

impl View for Plan {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let events = self.events.clone();
        let scheduler = Scheduler::new(State::new(TimeAxis::days(day(1).date(), 14)).binding())
            .resources([Resource::new(1, "Ana"), Resource::new(2, "Bruno"), Resource::new(3, "Lia")])
            .events(self.events.get())
            .selection(self.selected.binding())
            .on_change(move |change| {
                events.update(|all| {
                    if let Some(e) = all.iter_mut().find(|e| Some(e.id) == change.id) {
                        (e.resource, e.start, e.end) = (change.resource, change.start, change.end);
                    }
                });
            });
        cx.child(&scheduler)
    }
}

fn day(d: u8) -> TimePoint {
    TimePoint::from_date(Date::new(2026, 11, d).expect("a date"))
}

fn plan() -> (E2e, State<Vec<SchedulerEvent>>) {
    let events = State::new(vec![
        SchedulerEvent::new(7, 1, day(3), day(5), "Viagem"),
        SchedulerEvent::new(8, 2, day(6), day(7), "Feira").locked(true),
        SchedulerEvent::new(9, 3, day(8), day(9), "Visita"),
    ]);
    let view = Plan { events: events.clone(), selected: State::new(None) };
    let e2e = E2e::new(view, Theme::raven_light()).viewport(Size::new(1400.0, 700.0), 1.0);
    (e2e, events)
}

fn event(events: &State<Vec<SchedulerEvent>>, id: u64) -> SchedulerEvent {
    events.get().into_iter().find(|e| e.id == id).expect("the event")
}

#[test]
fn an_event_moves_and_stretches_by_steps_of_the_snap() {
    let (mut e2e, events) = plan();
    let step = event(&events, 7);
    SchedulerDriver::new(&mut e2e).move_event(7, 2).unwrap();
    let moved = event(&events, 7);
    assert!(moved.start > step.start, "{moved:?}");
    let axis = TimeAxis::days(day(1).date(), 14);
    let length = |e: &SchedulerEvent| axis.x_of(e.end) - axis.x_of(e.start);
    assert!((length(&moved) - length(&step)).abs() < 0.5, "moving keeps the length");
    SchedulerDriver::new(&mut e2e).resize_event(7, 1).unwrap();
    let longer = event(&events, 7);
    assert_eq!(longer.start, moved.start);
    assert!(longer.end > moved.end, "{longer:?}");
    SchedulerDriver::new(&mut e2e).move_event(7, -2).unwrap();
    assert!(event(&events, 7).start < longer.start);
}

#[test]
fn an_event_goes_to_another_resource_by_its_id() {
    let (mut e2e, events) = plan();
    SchedulerDriver::new(&mut e2e).move_to_resource(7, 3).unwrap();
    assert_eq!(event(&events, 7).resource, 3, "{}", e2e.snapshot());
    SchedulerDriver::new(&mut e2e).move_to_resource(7, 1).unwrap();
    assert_eq!(event(&events, 7).resource, 1);
    let missing = SchedulerDriver::new(&mut e2e).move_to_resource(7, 99).unwrap_err();
    assert_eq!(missing.code(), ErrorCode::NotFound);
    assert_eq!(event(&events, 7).resource, 1, "nothing moved");
}

#[test]
fn a_locked_event_does_not_move_and_the_driver_says_so() {
    let (mut e2e, events) = plan();
    let before = event(&events, 8);
    let stuck = SchedulerDriver::new(&mut e2e).move_event(8, 1).unwrap_err();
    assert_eq!(stuck.code(), ErrorCode::Expectation, "{stuck}");
    assert!(stuck.to_string().contains("locked"), "{stuck}");
    assert_eq!(event(&events, 8), before);
}

/// Two screens, one beside the other.
const SCREENS: [Rect; 2] = [Rect::new(0.0, 0.0, 1400.0, 900.0), Rect::new(1400.0, 0.0, 1920.0, 1080.0)];

/// An area with an editor and, in a dock under it, an output and a log.
fn work_area(content: impl Fn(&str) -> AnyView + 'static) -> (DockArea, State<DockLayout>) {
    let layout = State::new(
        DockLayout::new().center(DockNode::tabs(["editor"])).bottom(DockNode::tabs(["output", "log"]), 160.0),
    );
    let panels = vec![
        DockPanel::new("editor", "Editor"),
        DockPanel::new("output", "Saída"),
        DockPanel::new("log", "Log"),
    ];
    (DockArea::new(layout.binding(), panels, content).height(600.0), layout)
}

/// What a panel shows when the test does not mind.
fn words(id: &str) -> AnyView {
    Box::new(Text::new(format!("painel {id}")))
}

/// A session with room for the area.
fn wide(view: impl View + 'static) -> E2e {
    E2e::new(view, Theme::raven_light()).viewport(Size::new(1200.0, 700.0), 1.0)
}

/// The same with the two screens, the app on the first.
fn on_screens(view: impl View + 'static) -> E2e {
    wide(view).with_desktop(SCREENS, Point::new(40.0, 40.0))
}

fn dock(floatable: bool) -> (E2e, State<DockLayout>) {
    let (area, layout) = work_area(words);
    (wide(area.floatable(floatable)), layout)
}

#[test]
fn a_panel_floats_and_docks_back_by_its_id() {
    let (mut e2e, layout) = dock(true);
    DockDriver::new(&mut e2e).float("output").unwrap();
    assert!(layout.get().is_floating("output"));
    e2e.by_test_id("floating:output").expect().to_be_visible().unwrap();
    DockDriver::new(&mut e2e).dock_back("output").unwrap();
    assert!(!layout.get().is_floating("output"));
    e2e.by_test_id("panel:output").expect().to_be_visible().unwrap();
}

#[test]
fn a_panel_joins_another_by_its_id() {
    let (mut e2e, layout) = dock(true);
    DockDriver::new(&mut e2e).float("output").unwrap();
    // A panel dragged onto the tab of one that floats makes a window of two.
    DockDriver::new(&mut e2e).join("log", "output").unwrap();
    let layout = layout.get();
    assert_eq!(layout.floating_windows().len(), 1, "{layout:?}");
    assert!(layout.is_floating("log"));
}

#[test]
fn a_panel_the_area_refuses_does_not_join() {
    let layout =
        State::new(DockLayout::new().center(DockNode::tabs(["editor"])).left(DockNode::tabs(["log"]), 200.0));
    let panels = vec![DockPanel::new("editor", "Editor"), DockPanel::new("log", "Log")];
    let area =
        DockArea::new(layout.binding(), panels, |id| -> AnyView { Box::new(Text::new(id.to_owned())) })
            .on_change(|_, _, _| Err("fica onde está".into()))
            .height(600.0);
    let mut e2e = E2e::new(area, Theme::raven_light()).viewport(Size::new(1200.0, 700.0), 1.0);
    let refused = DockDriver::new(&mut e2e).join("log", "editor").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Expectation);
}

#[test]
fn an_area_that_does_not_float_says_so() {
    let (mut e2e, layout) = dock(false);
    let refused = DockDriver::new(&mut e2e).float("output").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Expectation);
    assert!(!layout.get().is_floating("output"));
}

#[test]
fn a_button_in_a_panel_of_its_own_window_changes_the_app() {
    let runs = State::new(0);
    let (area, _) = work_area(move |id| -> AnyView {
        let (times, run) = (runs.get(), runs.clone());
        if id == "output" {
            return Box::new(Button::new("Rodar").on_click(move || run.update(|n| *n += 1)).test_id("run"));
        }
        Box::new(Text::new(format!("rodou {times}")).test_id(format!("runs:{id}")))
    });
    let mut e2e = on_screens(area);
    DockDriver::new(&mut e2e).open_in_window("output").unwrap();
    e2e.window("Saída").unwrap().by_test_id("run").click().unwrap();
    e2e.by_test_id("runs:editor").expect().to_have_name("rodou 1").unwrap();
}

#[test]
fn a_tab_goes_to_the_second_screen_and_comes_back() {
    let (area, layout) = work_area(words);
    let mut e2e = on_screens(area);
    let on = |screen: usize| {
        let window = layout.get().screen_rect("output").expect("a window of the system");
        assert!(SCREENS[screen].contains(window.center()), "{window:?}");
    };
    DockDriver::new(&mut e2e).move_to_screen("output", 1).unwrap();
    on(1);
    e2e.window("Saída").unwrap().by_text("painel output").expect().to_be_visible().unwrap();
    // From there it goes by its bar, and lands beside the window of the app and not in it.
    DockDriver::new(&mut e2e).move_to_screen("output", 0).unwrap();
    on(0);
    DockDriver::new(&mut e2e).dock_back("output").unwrap();
    assert!(!layout.get().is_floating("output") && e2e.windows().is_empty());
    e2e.by_test_id("panel:output").expect().to_be_visible().unwrap();
}

#[test]
fn a_tab_leaves_the_window_it_shares_and_the_driver_works_from_inside_its_own() {
    let (area, layout) = work_area(words);
    layout.update(|now| {
        assert!(now.float("output", Rect::new(40.0, 40.0, 500.0, 300.0)));
        assert!(now.move_panel("log", DockDrop::Tab { beside: "output".to_owned(), at: 1 }));
        now.set_screen_rect("output", Some(Rect::new(1500.0, 100.0, 500.0, 300.0)));
    });
    let mut e2e = on_screens(area);
    assert_eq!(e2e.windows().len(), 1);
    DockDriver::new(&mut e2e).move_to_screen("log", 0).unwrap();
    let now = layout.get();
    assert_eq!(now.floating_windows().len(), 2, "each in its own window: {now:?}");
    assert_eq!(now.screen_rect("output"), Some(Rect::new(1500.0, 100.0, 500.0, 300.0)), "which stays");
    let mut log = e2e.window("Log").unwrap();
    DockDriver::new(&mut log).dock_back("log").unwrap();
    drop(log);
    e2e.by_test_id("panel:log").expect().to_be_visible().unwrap();
    assert_eq!(e2e.windows().len(), 1);
}

#[test]
fn with_one_window_only_the_driver_says_why() {
    let (mut e2e, layout) = dock(true);
    let before = layout.get();
    for drags in [false, true] {
        let mut dock = DockDriver::new(&mut e2e);
        let stuck = if drags { dock.move_to_screen("output", 1) } else { dock.open_in_window("output") };
        let stuck = stuck.unwrap_err();
        assert_eq!(stuck.code(), ErrorCode::Expectation, "{stuck}");
        assert!(stuck.message().contains("the session has one window only"), "{stuck}");
        assert!(stuck.fix().is_some_and(|fix| fix.contains("with_desktop")), "{stuck}");
    }
    assert_eq!(layout.get(), before);
}

#[test]
fn an_area_that_does_not_float_opens_no_window_and_says_so() {
    let (area, layout) = work_area(words);
    let mut e2e = on_screens(area.floatable(false));
    let refused = DockDriver::new(&mut e2e).open_in_window("output").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Expectation, "{refused}");
    assert!(refused.message().contains("its menu does not open it in a window"), "{refused}");
    assert_eq!(e2e.by_role(Role::MenuItem).count(), Ok(0), "and the menu closed");
    // A drag goes to the nearest place of the area instead.
    let refused = DockDriver::new(&mut e2e).move_to_screen("output", 1).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Expectation, "{refused}");
    assert!(refused.message().contains("it did not open in a window"), "{refused}");
    assert!(refused.fix().is_some_and(|fix| fix.contains("floatable")), "{refused}");
    assert!(!layout.get().is_floating("output") && e2e.windows().is_empty());
}

#[test]
fn a_window_the_app_refuses_fails_with_its_reason() {
    for drags in [false, true] {
        let (area, layout) = work_area(words);
        let mut e2e = on_screens(area.on_change(|_, _, change| match change {
            DockChange::OpenWindow { .. } => Err("fica onde está".into()),
            _ => Ok(()),
        }));
        let mut dock = DockDriver::new(&mut e2e);
        let refused = if drags { dock.move_to_screen("output", 1) } else { dock.open_in_window("output") };
        let refused = refused.unwrap_err();
        assert_eq!(refused.code(), ErrorCode::Expectation, "{refused}");
        let why = "#panel:output: it did not open in a window; the app says \"fica onde está\"";
        assert_eq!(refused.message(), why);
        assert!(refused.fix().is_some_and(|fix| fix.contains("on_change")), "{refused}");
        assert!(!layout.get().is_floating("output") && e2e.windows().is_empty());
    }
}

#[test]
fn a_window_the_app_holds_fails_with_where_it_is_and_the_reason() {
    let (area, layout) = work_area(words);
    let mut e2e = on_screens(area.on_change(|_, _, change| match change {
        DockChange::Place { .. } => Err("fica nesta tela".into()),
        DockChange::Dock { .. } => Err("fica fora".into()),
        _ => Ok(()),
    }));
    DockDriver::new(&mut e2e).open_in_window("output").unwrap();
    let before = layout.get();
    let at = before.screen_rect("output").expect("a window of the system").origin;
    let refused = DockDriver::new(&mut e2e).move_to_screen("output", 1).unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Expectation, "{refused}");
    let why = format!("it did not go to screen 1; its window is at {:.0},{:.0}", at.x, at.y);
    assert_eq!(refused.message(), format!("#panel:output: {why}; the app says \"fica nesta tela\""));
    let refused = DockDriver::new(&mut e2e).dock_back("output").unwrap_err();
    assert_eq!(refused.code(), ErrorCode::Expectation, "{refused}");
    let why = "#floating:output: it is still in its own window; the app says \"fica fora\"";
    assert_eq!(refused.message(), why);
    assert_eq!(layout.get(), before);
}

#[test]
fn a_screen_that_is_not_there_or_has_no_room_says_so() {
    let (area, _) = work_area(words);
    // The window of the app covers the first screen.
    let screens = [Rect::new(0.0, 0.0, 1200.0, 700.0), Rect::new(1200.0, 0.0, 1920.0, 1080.0)];
    let mut e2e = wide(area).with_desktop(screens, Point::ZERO);
    let missing = DockDriver::new(&mut e2e).move_to_screen("output", 2).unwrap_err();
    assert_eq!(missing.code(), ErrorCode::Expectation, "{missing}");
    assert!(missing.message().contains("no screen 2; the desktop has 2, counted from 0"), "{missing}");
    DockDriver::new(&mut e2e).move_to_screen("output", 1).unwrap();
    let full = DockDriver::new(&mut e2e).move_to_screen("output", 0).unwrap_err();
    assert_eq!(full.code(), ErrorCode::Expectation, "{full}");
    assert!(full.message().contains("no free spot on screen 0"), "{full}");
}

#[test]
fn the_driver_finds_the_item_in_portuguese_too() {
    let (area, layout) = work_area(words);
    let mut e2e = on_screens(Localized::new(Labels::pt_br(), area));
    DockDriver::new(&mut e2e).open_in_window("output").unwrap();
    assert!(layout.get().screen_rect("output").is_some());
}

#[test]
fn the_arrows_move_the_event_that_was_clicked_not_the_one_that_had_the_focus() {
    let (mut e2e, events) = plan();
    let (first, before) = (event(&events, 7), event(&events, 9));
    SchedulerDriver::new(&mut e2e).move_event(9, 1).unwrap();
    assert!(event(&events, 9).start > before.start);
    assert_eq!(event(&events, 7), first, "the first event, the keyboard's way in before the click, stays");
}
