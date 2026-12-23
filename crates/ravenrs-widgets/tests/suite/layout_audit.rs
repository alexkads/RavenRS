//! `Ui::layout_audit`: what it finds in a page whose layout went wrong with no error to tell it, how it
//! says so, and what it leaves alone because it is meant to be that way.
#![allow(clippy::expect_used, clippy::unwrap_used, reason = "test helpers fail loudly")]

use ravenrs_core::{Color, Insets, Role, Size};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::Theme;
use ravenrs_widgets::*;

/// `page` in a window of 800 × 600, three frames after it opened.
fn shown(page: impl View + 'static) -> Ui {
    let mut ui = Ui::new(page, Theme::raven_light());
    ui.set_viewport(Size::new(800.0, 600.0), 1.0);
    for frame in 0..3 {
        ui.set_time(f64::from(frame) / 60.0);
        ui.update();
    }
    ui
}

/// What the audit says of the latest frame, one finding on each line.
fn lines(ui: &mut Ui) -> Vec<String> {
    ui.layout_audit().to_string().lines().map(str::to_owned).collect()
}

/// What the audit says of `page` once it is shown.
fn found(page: impl View + 'static) -> Vec<String> {
    lines(&mut shown(page))
}

/// Where the part called `name` ends, as a screen reader is told.
fn bottom_of(ui: &mut Ui, name: &str) -> f32 {
    let tree = ui.access_tree();
    tree.nodes.iter().find(|said| said.name.as_deref() == Some(name)).unwrap().bounds.max_y()
}

/// A box that shows, and that says nothing to a screen reader.
fn block(height: f32) -> Styled<Spacer> {
    Spacer::new().background(Color::WHITE).frame(Some(50.0), Some(height))
}

/// A stack left with nothing in it: what it was made for did not come.
fn hollow() -> VStack<(Option<Text>,)> {
    VStack::new((None,))
}

#[test]
fn a_part_with_no_size_is_told_with_the_spacing_it_costs() {
    let page = VStack::new((Button::new("Salvar"), hollow(), Button::new("Cancelar")));
    let audit = shown(page).layout_audit();
    let [finding] = audit.findings() else { panic!("one finding, not:\n{audit}") };
    assert_eq!(finding.issue(), LayoutIssue::EmptyInFlow);
    assert_eq!((finding.path(), finding.pixels()), ("Window", 16.0));
    assert_eq!(
        finding.to_string(),
        r#"Window: a part with no size after Button "Salvar" costs 16 px of spacing"#
    );
    let whole = shown(VStack::new((Button::new("Salvar"), Button::new("Cancelar")))).layout_audit();
    assert!(whole.is_empty(), "{whole}");
}

#[test]
fn it_says_where_the_part_is_by_what_is_beside_it() {
    let long = "Um aviso longo, que conta com calma tudo o que houve com o envio";
    let texts = HStack::new((Button::new("Salvar"), Text::new(""), Button::new("Cancelar"))).spacing(8.0);
    let cases: [(AnyView, &str); 7] = [
        (
            Box::new(VStack::new((Button::new("Salvar"), hollow(), hollow(), hollow(), block(20.0)))),
            r#"Window: 3 parts with no size after Button "Salvar" cost 48 px of spacing"#,
        ),
        (
            Box::new(VStack::new((hollow(), Button::new("Cancelar")))),
            r#"Window: a part with no size before Button "Cancelar" costs 16 px of spacing"#,
        ),
        (
            Box::new(VStack::new((block(20.0), hollow(), block(20.0)))),
            "Window: a part with no size, child 2 of 3, costs 16 px of spacing",
        ),
        (
            Box::new(VStack::new((block(20.0), hollow(), hollow(), block(20.0)))),
            "Window: 2 parts with no size, children 2 to 3 of 4, cost 32 px of spacing",
        ),
        // With nothing else in the stack, the first one has no spacing around it.
        (
            Box::new(VStack::new((hollow(), hollow()))),
            "Window: a part with no size, child 2 of 2, costs 16 px of spacing",
        ),
        (Box::new(texts), r#"Window: a part with no size after Button "Salvar" costs 8 px of spacing"#),
        (
            Box::new(VStack::new((Text::new(long), hollow()))),
            "Window: a part with no size after Label \"Um aviso longo, que conta com calma tudo…\" \
             costs 16 px of spacing",
        ),
    ];
    for (page, said) in cases {
        assert_eq!(found(page), [said]);
    }
}

/// A decoration with nothing in it, which a screen reader is not told of.
struct Unsaid;

impl View for Unsaid {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let node = cx.child(&hollow());
        cx.semantics(node, Semantics::hidden());
        node
    }
}

#[test]
fn what_takes_no_place_or_is_empty_on_purpose_is_left_alone() {
    let closed = State::new(false);
    let beside_a_spacer = HStack::new((Text::new("Total"), Text::new(""), Spacer::new()));
    let apart = HStack::new((Text::new("Início"), hollow(), Text::new("Fim"))).width(400.0);
    let list = VirtualList::new(40, |i| Text::new(format!("Linha {i}"))).row_height(30.0).height(120.0);
    let footer = || Footer::new().right((Footer::text("v1"),));
    let parts: [(&str, AnyView); 16] = [
        ("None", Box::new(None::<Text>)),
        ("Nothing", Box::new(Nothing)),
        ("a stack made from an empty list", Box::new(VStack::new(Vec::<Text>::new()))),
        ("a spacer", Box::new(Spacer::new())),
        ("an empty text beside a spacer", Box::new(beside_a_spacer)),
        ("a stack that spreads what it holds", Box::new(apart.justify(Justify::SpaceBetween))),
        ("a part with a height of zero", Box::new(hollow().height(0.0))),
        ("a divider", Box::new(Divider::horizontal())),
        ("a closed dialog", Box::new(Dialog::new(closed.binding(), "Filial").content(Text::new("Nome")))),
        ("a closed collapse", Box::new(Collapse::new(false, Text::new("Mais")))),
        ("layers", Box::new(ZStack::new((Button::new("Embaixo"), Text::new("Em cima"))))),
        ("a list that scrolls", Box::new(list)),
        ("a decoration", Box::new(Unsaid)),
        ("a footer with nothing on the left", Box::new(footer())),
        ("a footer in three columns, one empty", Box::new(footer().center((Footer::link("Ajuda"),)))),
        ("a stacked footer, one area empty", Box::new(footer().left(Vec::<Text>::new()).stacked())),
    ];
    for (what, part) in parts {
        let said = found(VStack::new((Button::new("Salvar"), part, Button::new("Cancelar"))));
        assert!(said.is_empty(), "{what}: {said:?}");
    }
}

/// What is made to fill its place, as a grid is: a block 100 px tall and maybe something under it.
struct Filler(Option<AnyView>);

impl View for Filler {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let children = [cx.child(&block(100.0)), cx.child(&self.0)];
        let style = LayoutStyle {
            grow: 1.0,
            align: Align::Stretch,
            align_self: Some(Align::Stretch),
            ..LayoutStyle::stack(Axis::Vertical)
        };
        let node = cx.container(style, &children, Paint::None);
        cx.semantics(node, Semantics::new(Role::List).name("Fila"));
        cx.fills(node);
        node
    }
}

fn filler() -> Filler {
    Filler(None)
}

#[test]
fn a_part_that_fills_and_ends_too_soon_is_told_with_the_room_under_it() {
    let audit = shown(VStack::new((block(40.0), filler())).spacing(10.0)).layout_audit();
    let [finding] = audit.findings() else { panic!("one finding, not:\n{audit}") };
    assert_eq!(finding.issue(), LayoutIssue::RoomLeft);
    assert_eq!((finding.path(), finding.pixels()), (r#"Window > List "Fila""#, 450.0));

    let cases: [(&str, AnyView, f32); 5] = [
        ("with a footer under it", Box::new(VStack::new((filler(), block(40.0))).spacing(10.0)), 450.0),
        ("beside something taller", Box::new(HStack::new((VStack::new((filler(),)), block(300.0)))), 500.0),
        (
            "in a scroll with room to spare",
            Box::new(ScrollView::new((VStack::new((block(40.0), filler())),))),
            444.0,
        ),
        ("around another that fills", Box::new(VStack::new((Filler(Some(Box::new(filler()))),))), 400.0),
        ("under two stacks", Box::new(VStack::new((VStack::new((filler(),)),))), 500.0),
    ];
    for (what, page, pixels) in cases {
        let said = format!(r#"Window > List "Fila" fills its place, but {pixels} px stay empty under it"#);
        assert_eq!(found(page), [said], "{what}");
    }
}

#[test]
fn a_part_that_gets_to_the_end_of_its_place_is_left_alone() {
    let centered = VStack::new((VStack::new((filler(),)),)).justify(Justify::Center);
    let pages: [(&str, AnyView); 7] = [
        ("alone in the window", Box::new(filler())),
        ("in a column that grows, over a footer", Box::new(VStack::new((filler(), block(40.0))).grow(1.0))),
        ("sharing the room with a spacer", Box::new(VStack::new((filler(), Spacer::new())).grow(1.0))),
        ("in a column that centers it", Box::new(centered.grow(1.0))),
        ("in a column with a height of its own", Box::new(VStack::new((filler(),)).height(300.0))),
        ("straight in a scroll", Box::new(ScrollView::new((filler(),)))),
        (
            "at the end of a scroll longer than the window",
            Box::new(ScrollView::new((VStack::new((block(900.0), filler())),))),
        ),
    ];
    for (what, page) in pages {
        let said = found(page);
        assert!(said.is_empty(), "{what}: {said:?}");
    }
}

#[test]
fn only_an_open_dialog_is_looked_at_as_only_it_can_be_used() {
    let open = State::new(true);
    let short = VStack::new((VStack::new((filler(),)),)).height(300.0);
    let mut ui = shown(VStack::new((filler(), Dialog::new(open.binding(), "Filial").content(short))));
    assert_eq!(
        lines(&mut ui),
        [r#"Window > Dialog "Filial" > List "Fila" fills its place, but 200 px stay empty under it"#]
    );
    open.set(false);
    ui.update();
    assert_eq!(lines(&mut ui), [r#"Window > List "Fila" fills its place, but 500 px stay empty under it"#]);
}

#[test]
fn a_layer_over_the_page_is_looked_at_with_it() {
    let open = State::new(true);
    let filters = VStack::new((Button::new("Aplicar"), hollow()));
    let page = VStack::new((
        Popover::new(open.binding(), Button::new("Filtros"), filters),
        hollow(),
        Button::new("Salvar"),
    ));
    assert_eq!(
        found(page),
        [
            r#"Window: a part with no size after Button "Filtros" costs 16 px of spacing"#,
            r#"Window: a part with no size after Button "Aplicar" costs 16 px of spacing"#,
        ]
    );
}

fn grid() -> DataGrid {
    let rows = Vec::from(["Docker", "Grafana", "Vault"].map(|name| vec![Value::from(name)]));
    DataGrid::new(GridData::new(rows), [GridColumn::text("Nome").fill()])
}

/// A page as an app has it: a title, a notice that may have nothing to say, a grid and a button.
fn plugins(notice: Option<AnyView>, grid: DataGrid) -> VStack<(Text, Option<AnyView>, DataGrid, Button)> {
    VStack::new((Text::new("Plugins"), notice, grid, Button::new("Atualizar"))).spacing(12.0)
}

#[test]
fn a_page_with_a_grid_that_ends_halfway_is_told_where_and_by_how_much() {
    let mut ui = shown(plugins(Some(Box::new(hollow())), grid()));
    let left = 600.0 - bottom_of(&mut ui, "Atualizar");
    assert!(left > 100.0, "the page ends well before the window: {left}");
    assert_eq!(
        lines(&mut ui),
        [
            r#"Window: a part with no size after Label "Plugins" costs 12 px of spacing"#.to_owned(),
            format!(r#"Window > Grid "Data grid" fills its place, but {left} px stay empty under it"#),
        ]
    );

    let mended = found(plugins(None, grid()).grow(1.0));
    assert!(mended.is_empty(), "with the column growing and no empty stack: {mended:?}");
    let short = found(plugins(None, grid().height(260.0)));
    assert!(short.is_empty(), "a grid as tall as it was told to be: {short:?}");
}

#[test]
fn a_log_and_a_dock_area_that_fill_are_told_as_a_grid_is() {
    let log = || {
        let buffer = LogBuffer::new();
        buffer.push("Compilando\nTestando\nPronto");
        LogView::new(buffer).fill().label("Saída")
    };
    let mut ui = shown(VStack::new((log(),)));
    let left = 600.0 - bottom_of(&mut ui, "Saída");
    assert_eq!(
        lines(&mut ui),
        [format!(r#"Window > List "Saída" fills its place, but {left} px stay empty under it"#)]
    );
    assert!(found(log()).is_empty());

    let layout = State::new(DockLayout::new().center(DockNode::tabs(["editor"])));
    let dock = || {
        let panels = vec![DockPanel::new("editor", "Editor")];
        DockArea::new(layout.binding(), panels, |id| -> AnyView { Box::new(Text::new(id.to_owned())) })
            .label("Painéis")
    };
    assert_eq!(
        found(VStack::new((dock(),))),
        [r#"Window > Group "Painéis" fills its place, but 600 px stay empty under it"#]
    );
    assert!(found(dock()).is_empty());
}

/// What slides to its place each time that changes.
struct Sliding(AnyView);

impl View for Sliding {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let part = cx.child(&self.0);
        let motion = Motion::new().layout(cx.theme().motion.snappy);
        cx.motion(part, motion);
        part
    }
}

/// A row that learns only on the second frame that what it holds goes 200 px further in.
struct Late(AnyView);

impl View for Late {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let opening = cx.now() == 0.0;
        if opening {
            cx.wake_at(1.0 / 60.0);
        }
        let part = cx.child(&self.0);
        let padding = Insets { left: if opening { 0.0 } else { 200.0 }, ..Insets::ZERO };
        cx.container(LayoutStyle { padding, ..LayoutStyle::stack(Axis::Horizontal) }, &[part], Paint::None)
    }
}

/// `part` sliding into its place while the page opens.
fn late(part: impl View + 'static) -> Late {
    Late(Box::new(Sliding(Box::new(part))))
}

/// A control made by hand, whose thumb slides.
struct Switch;

impl View for Switch {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let thumb = cx.child(&late(block(20.0)));
        let node = cx.container(LayoutStyle::stack(Axis::Horizontal), &[thumb], Paint::None);
        cx.semantics(node, Semantics::new(Role::Switch).name("Ligar docker"));
        cx.focusable(node, 4.0);
        node
    }
}

#[test]
fn what_slides_as_the_page_opens_is_told_until_it_stops() {
    let mut ui = shown(late(Button::new("Ligar")));
    assert_eq!(lines(&mut ui), [r#"Window > Button "Ligar" is still sliding into place"#]);
    let audit = ui.layout_audit();
    let finding = &audit.findings()[0];
    assert_eq!((finding.issue(), finding.pixels()), (LayoutIssue::StillMoving, 0.0));
    for frame in 3..120 {
        ui.set_time(f64::from(frame) / 60.0);
        ui.update();
    }
    let settled = lines(&mut ui);
    assert!(settled.is_empty(), "{settled:?}");
}

#[test]
fn a_part_that_slides_is_told_by_what_it_is_or_holds_or_is_in() {
    // What goes along with the part around it does not slide by itself.
    let column = VStack::new((Sliding(Box::new(Button::new("Ligar"))),));
    let cases: [(AnyView, &str); 3] = [
        (Box::new(late(column)), r#"Window: the part with Button "Ligar" is still sliding into place"#),
        (Box::new(late(block(20.0))), "Window: a part is still sliding into place"),
        (Box::new(Switch), r#"Window > Switch "Ligar docker" is still sliding into place"#),
    ];
    for (page, said) in cases {
        assert_eq!(found(page), [said]);
    }
}

#[test]
fn looking_builds_moves_and_paints_nothing() {
    let seen = |ui: &Ui| {
        let scene = ui.scene().primitives().to_vec();
        (ui.stats(), ui.is_animating(), ui.needs_redraw(), ui.next_wake(), scene)
    };
    let mut ui = shown(late(Button::new("Ligar")));
    let before = seen(&ui);
    assert!(!ui.layout_audit().is_empty());
    assert_eq!(seen(&ui), before);
}
