//! Geometry and behavior of layout containers, modifiers, cards, images,
//! navigation and view utilities, checked through the painted scene.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::Cell;
use std::rc::Rc;

use ravenrs_core::{Brush, Color, Event, ImageData, Point, PointerButton, Primitive, Quad, Rect, Size};
use ravenrs_layout::{Align, Axis, Justify, LayoutStyle};
use ravenrs_reactive::State;
use ravenrs_style::{Semantic, Theme};
use ravenrs_widgets::*;

const RED: u32 = 0xff0000;

fn ui_at(view: impl View + 'static, w: f32, h: f32) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(w, h), 1.0);
    ui.update();
    ui
}

fn ui(view: impl View + 'static) -> Ui {
    ui_at(view, 800.0, 600.0)
}

fn quads(ui: &Ui) -> Vec<Quad> {
    ui.scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Quad(q) = p { Some(*q) } else { None })
        .collect()
}

fn fill_rect(ui: &Ui, color: Color) -> Rect {
    quads(ui)
        .into_iter()
        .find(|q| q.fill == Brush::Solid(color))
        .map(|q| q.rect)
        .expect("quad with that fill")
}

/// A fixed-size colored block, so positions can be read back from the scene.
fn block(color: u32, w: f32, h: f32) -> Styled<Spacer> {
    Spacer::new().background(Color::hex(color)).frame(Some(w), Some(h))
}

fn click(ui: &mut Ui, at: Point) {
    ui.handle_event(&Event::PointerMove { position: at });
    ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
    ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
    ui.update();
}

#[test]
fn hstack_spacing_justify_and_alignment() {
    let ui = ui(HStack::new((block(RED, 40.0, 20.0), block(0x00ff00, 40.0, 60.0)))
        .spacing(10.0)
        .padding(5.0)
        .align(Align::End)
        .width(300.0)
        .justify(Justify::End));
    let (a, b) = (fill_rect(&ui, Color::hex(RED)), fill_rect(&ui, Color::hex(0x00ff00)));
    assert_eq!(b.max_x(), 295.0, "justified to the end inside the padding");
    assert_eq!(b.x() - a.max_x(), 10.0);
    assert_eq!(a.max_y(), b.max_y(), "bottom-aligned");
}

#[test]
fn space_between_and_wrapping() {
    let ui1 = ui(HStack::new((block(RED, 40.0, 20.0), block(0x00ff00, 40.0, 20.0)))
        .width(300.0)
        .justify(Justify::SpaceBetween));
    assert_eq!(fill_rect(&ui1, Color::hex(0x00ff00)).max_x(), 300.0);
    let ui2 = ui(HStack::new((block(RED, 120.0, 20.0), block(0x00ff00, 120.0, 20.0)))
        .width(200.0)
        .spacing(0.0)
        .wrap());
    assert_eq!(fill_rect(&ui2, Color::hex(0x00ff00)).y(), 20.0, "the second block wraps to a new line");
}

/// Where the second of two blocks 20 tall starts in a column with a gap of 14 and `between` in it.
fn second_block_under(between: impl View + 'static) -> f32 {
    let (first, second) = (block(RED, 10.0, 20.0), block(0x00ff00, 10.0, 20.0));
    fill_rect(&ui(VStack::new((first, between, second)).spacing(14.0)), Color::hex(0x00ff00)).y()
}

#[test]
fn nothing_and_an_empty_stack_take_no_gap() {
    assert_eq!(second_block_under(block(0x0000ff, 10.0, 5.0)), 53.0, "what is there has a gap of its own");
    assert_eq!(second_block_under(Nothing), 34.0);
    assert_eq!(second_block_under(None::<Text>), 34.0);
    assert_eq!(second_block_under(VStack::new(Vec::<Text>::new())), 34.0);
    assert_eq!(second_block_under(HStack::new(Vec::<Text>::new())), 34.0);
    assert_eq!(second_block_under(Grid::new(3, Vec::<Text>::new())), 34.0);
}

/// A stack with nothing inside, made as a component makes its boxes.
struct Hollow(fn(&mut BuildCx<'_>) -> NodeId);

impl View for Hollow {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        (self.0)(cx)
    }
}

#[test]
fn an_empty_stack_that_paints_keeps_its_place() {
    let bare = Hollow(|cx| cx.container(LayoutStyle::stack(Axis::Vertical), &[], Paint::None));
    assert_eq!(second_block_under(bare), 34.0);
    let painted = Hollow(|cx| {
        let paint = Paint::Quad(QuadPaint::new(Color::hex(0x0000ff)));
        cx.container(LayoutStyle::stack(Axis::Vertical), &[], paint)
    });
    assert_eq!(second_block_under(painted), 48.0);
    let anchor = Hollow(|cx| {
        let node = cx.container(LayoutStyle::stack(Axis::Vertical), &[], Paint::None);
        cx.overlay(node, Placement::Below, &Text::new("Layer"), None);
        node
    });
    assert_eq!(second_block_under(anchor), 48.0, "a layer stands by where it is");
}

#[test]
fn a_view_that_measures_itself_through_an_empty_stack_still_hears_its_width() {
    struct Ruler(Rc<Cell<f32>>);
    impl View for Ruler {
        fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
            if let Some(room) = cx.scroll_viewport() {
                self.0.set(room.width);
            }
            let style =
                LayoutStyle { align_self: Some(Align::Stretch), ..LayoutStyle::stack(Axis::Vertical) };
            let node = cx.container(style, &[], Paint::None);
            cx.report_frame(node);
            node
        }
    }
    let heard = Rc::new(Cell::new(0.0));
    let _ui = ui(VStack::new((Text::new("above"), Ruler(heard.clone()))));
    assert_eq!(heard.get(), 800.0);
}

#[test]
fn modifiers_paint_and_size() {
    let ui = ui(VStack::new((Text::new("x")
        .padding((4.0, 8.0))
        .background(Color::hex(RED))
        .corner_radius(6.0)
        .border(2.0, Semantic::Border)
        .shadow(ravenrs_core::Shadow::soft())
        .width(120.0)
        .height(40.0),)));
    let q = quads(&ui).into_iter().find(|q| q.fill == Brush::Solid(Color::hex(RED))).expect("styled box");
    assert_eq!(q.rect.size, Size::new(120.0, 40.0));
    assert_eq!(q.corner_radii, [6.0; 4]);
    assert_eq!(q.border.map(|b| b.width), Some(2.0));
    assert!(q.shadow.is_some());
}

#[test]
fn stretch_centered_grow_and_max_width() {
    let ui = ui(VStack::new((
        // No explicit width: `stretch` decides (an explicit width would win, as in CSS).
        Spacer::new().background(Color::hex(RED)).frame(None, Some(10.0)).stretch(),
        HStack::new((block(0x00ff00, 10.0, 10.0).grow(1.0), block(0x0000ff, 10.0, 10.0))).width(200.0),
        Text::new("centered").centered().background(Color::hex(0xffff00)).width(300.0).max_width(250.0),
    )));
    assert_eq!(fill_rect(&ui, Color::hex(RED)).width(), 800.0, "stretch fills the stack's width");
    // 200 − 10 for the other block − 16 default spacing.
    assert_eq!(fill_rect(&ui, Color::hex(0x00ff00)).width(), 174.0, "grow takes the free space");
    assert_eq!(fill_rect(&ui, Color::hex(0xffff00)).width(), 250.0, "max_width caps width");
}

#[test]
fn cards_follow_their_options() {
    let theme = Theme::raven_dark();
    let plain = ui(VStack::new((Card::new(Text::new("a"))
        .no_shadow()
        .border(false)
        .padding(4.0)
        .fill(Color::hex(RED)),)));
    let q = quads(&plain).into_iter().find(|q| q.fill == Brush::Solid(Color::hex(RED))).expect("card");
    assert!(q.shadow.is_none() && q.border.is_none());
    assert_eq!(q.corner_radii, [theme.radii.xl; 4], "default radius is radius-xl");
    let glass = ui(VStack::new((GlassCard::new(Text::new("g"))
        .corner_radius(10.0)
        .padding(8.0)
        .shadow(ravenrs_core::Shadow::raised()),)));
    let g = quads(&glass)
        .into_iter()
        .find(|q| matches!(q.fill, Brush::Solid(c) if c.a < 0.5 && c.a > 0.0))
        .expect("translucent glass");
    assert_eq!(g.corner_radii, [10.0; 4]);
}

#[test]
fn images_size_themselves_and_honor_modes() {
    let img = ImageData::from_fn(200, 100, |_, _| Color::WHITE).expect("image");
    let images = |ui: &Ui| -> Vec<ravenrs_core::ImageQuad> {
        ui.scene()
            .primitives()
            .iter()
            .filter_map(|p| if let Primitive::Image(i) = p { Some(i.clone()) } else { None })
            .collect()
    };
    let natural = ui(VStack::new((Image::new(img.clone()),)));
    assert_eq!(images(&natural)[0].rect.size, Size::new(200.0, 100.0), "natural size in logical pixels");
    let by_width = ui(VStack::new((Image::new(img.clone()).width(100.0).opacity(0.5),)));
    let i = &images(&by_width)[0];
    assert_eq!(i.rect.size, Size::new(100.0, 50.0), "height follows the aspect ratio");
    assert_eq!(i.opacity, 0.5);
    let fit = ui(VStack::new((Image::new(img.clone())
        .size(100.0, 100.0)
        .content_mode(ContentMode::Fit)
        .corner_radius(8.0),)));
    let f = &images(&fit)[0];
    assert_eq!((f.rect.height(), f.corner_radii[0]), (50.0, 8.0));
    let fill = ui(VStack::new((Image::new(img).size(100.0, 100.0).content_mode(ContentMode::Fill),)));
    assert_eq!(images(&fill)[0].uv, [0.0, 0.0, 1.0, 1.0]);
}

#[test]
fn tabs_switch_on_click_and_keep_the_bar() {
    let sel = State::new(0_usize);
    let mut ui = ui(VStack::new((Tabs::new(sel.binding())
        .tab("One", Text::new("first"))
        .tab("Two", Text::new("second")),)));
    // The second tab label starts after "One" (~30px) + 24px spacing.
    let x = (40..200).step_by(2).map(|x| x as f32).find(|&x| {
        ui.handle_event(&Event::PointerMove { position: Point::new(x, 15.0) });
        ui.cursor() == ravenrs_core::CursorIcon::Pointer && x > 45.0
    });
    click(&mut ui, Point::new(x.expect("second tab") + 4.0, 15.0));
    assert_eq!(sel.get(), 1);
}

#[test]
fn sidebar_items_breadcrumb_and_accordion() {
    let picked = Rc::new(Cell::new(false));
    let p = picked.clone();
    let mut ui = ui_at(
        HStack::new((
            Sidebar::new((
                SidebarSection::new("Main"),
                SidebarItem::new(IconName::House, "Home").count("3").selected(true),
                SidebarItem::new(IconName::Settings, "Settings").on_click(move || p.set(true)),
            ))
            .width(200.0),
            VStack::new((
                Breadcrumb::new(["A", "B", "C"]),
                Accordion::new(vec![
                    Disclosure::new("One", Text::new("1")).open(true),
                    Disclosure::new("Two", Text::new("2")),
                ]),
            ))
            .grow(1.0),
        )),
        800.0,
        400.0,
    );
    // Section caption (16 top padding + caption + 6) then two 36px rows with 2px spacing.
    let settings_y = quads(&ui)
        .iter()
        .filter(|q| q.rect.height() == 36.0 && q.rect.x() < 200.0)
        .map(|q| q.rect.center().y)
        .fold(0.0, f32::max);
    click(&mut ui, Point::new(100.0, settings_y));
    assert!(picked.get());
}

#[test]
fn view_utilities() {
    // Option<V>, Vec<V> sequences, boxed views, Keyed resets state, responsive switches.
    let show = State::new(true);
    let key = State::new(1_u64);
    let (s, k) = (show.clone(), key.clone());
    let mut ui = ui_at(
        view_fn(move || {
            let items: Vec<AnyView> =
                vec![Box::new(Text::new("boxed")), Box::new(s.get().then(|| Text::new("optional")))];
            VStack::new((
                VStack::new(items),
                Keyed::new(k.get(), Disclosure::new("Keyed", Text::new("inside"))),
                responsive(|size| -> AnyView {
                    if size.width > 500.0 {
                        Box::new(Text::new("wide"))
                    } else {
                        Box::new(Text::new("narrow!"))
                    }
                }),
            ))
        }),
        800.0,
        600.0,
    );
    let runs = |ui: &Ui| ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Glyphs(_))).count();
    let with_optional = runs(&ui);
    show.set(false);
    ui.update();
    assert_eq!(runs(&ui), with_optional - 1, "None renders nothing");
    // Open the keyed disclosure, then change its key: it starts closed again.
    let header = quads(&ui)
        .into_iter()
        .map(|q| q.rect)
        .find(|r| r.height() > 30.0 && r.height() < 50.0)
        .expect("disclosure header");
    click(&mut ui, header.center());
    let open = runs(&ui);
    key.set(2);
    ui.update();
    assert_eq!(runs(&ui), open - 1, "a new key is a new view with fresh state");
    ui.set_viewport(Size::new(400.0, 600.0), 1.0);
    ui.update();
    let narrow: Vec<usize> = ui
        .scene()
        .primitives()
        .iter()
        .filter_map(|p| if let Primitive::Glyphs(g) = p { Some(g.glyphs.len()) } else { None })
        .collect();
    assert!(narrow.contains(&7), "responsive layout switched to the narrow branch");
}

#[test]
fn canvas_icon_fill_and_grid() {
    let drawn = Rc::new(Cell::new(Rect::ZERO));
    let d = drawn.clone();
    let ui = ui(VStack::new((
        HStack::new((Canvas::new(move |f, _| d.set(f)).grow(1.0), block(RED, 50.0, 10.0))).width(300.0),
        Icon::new(IconName::Search).size(24.0).color(Color::hex(0x00ff00)),
        Grid::new(
            3,
            vec![
                block(0x0000ff, 10.0, 10.0),
                block(0x0000ff, 10.0, 10.0),
                block(0x0000ff, 10.0, 10.0),
                block(0xffff00, 10.0, 10.0),
            ],
        )
        .spacing(6.0),
    )));
    // 300 wide − 50 for the block − 16 default spacing.
    assert_eq!(drawn.get().width(), 234.0, "a growing canvas fills the free space");
    let icon = ui
        .scene()
        .primitives()
        .iter()
        .find_map(|p| if let Primitive::Glyphs(g) = p { Some(g.clone()) } else { None })
        .expect("icon glyph");
    assert_eq!((icon.size, icon.color), (24.0, Color::hex(0x00ff00)));
    assert!(
        fill_rect(&ui, Color::hex(0xffff00)).y() > fill_rect(&ui, Color::hex(0x0000ff)).y(),
        "the fourth cell starts a new row"
    );
    assert_eq!(
        Fill::from(Semantic::Accent).resolve(&Theme::raven_dark()),
        Theme::raven_dark().color(Semantic::Accent)
    );
}

/// The x of the first glyph painted, and of the last glyph's end.
fn glyph_span(ui: &Ui) -> (f32, f32) {
    let mut span = (f32::MAX, f32::MIN);
    for p in ui.scene().primitives() {
        if let Primitive::Glyphs(run) = p {
            for g in &run.glyphs {
                span.0 = span.0.min(g.x);
                span.1 = span.1.max(g.x);
            }
        }
    }
    span
}

#[test]
fn text_sits_in_the_middle_or_at_the_end_of_the_width_it_is_stretched_to() {
    let at = |align: TextAlign| {
        let view = VStack::new((Text::new("Título").align(align),)).align(Align::Stretch).width(400.0);
        glyph_span(&ui_at(view, 400.0, 100.0))
    };
    let start = at(TextAlign::Start);
    let center = at(TextAlign::Center);
    let end = at(TextAlign::End);
    assert!(start.0 < 5.0, "{start:?}");
    // The words are the same width, moved: to the middle, then to the end.
    let shift = center.0 - start.0;
    assert!((150.0..250.0).contains(&(center.0 + (center.1 - center.0) / 2.0)), "{center:?}");
    assert!((end.0 - start.0 - 2.0 * shift).abs() < 2.0, "{start:?} {center:?} {end:?}");
}

#[test]
fn a_paragraph_beside_an_icon_wraps_inside_its_card() {
    let long = "Uma frase longa ao lado de um ícone, dentro de um cartão estreito. ".repeat(6);
    let paragraph = long.trim().to_owned();
    let card = Card::new(
        HStack::new((Icon::new(IconName::Info), VStack::new((Text::new(paragraph.clone()),)).grow(1.0)))
            .spacing(8.0)
            .align(Align::Start),
    );
    let mut ui = ui(VStack::new((card,)).width(600.0));
    let tree = ui.access_tree();
    let text =
        tree.nodes.iter().find(|n| n.name.as_deref() == Some(paragraph.as_str())).expect("the paragraph");
    let card = quads(&ui).into_iter().map(|q| q.rect).find(|r| r.height() > 30.0).expect("the card");
    assert!((card.width() - 600.0).abs() < 0.5, "the card holds to its column: {card:?}");
    let card_right = card.max_x();
    assert!(
        text.bounds.max_x() <= card_right + 0.5,
        "the text ends at {} past the card at {card_right}",
        text.bounds.max_x()
    );
    assert!(text.bounds.height() > 30.0, "it took more than one line: {:?}", text.bounds);
}

#[test]
fn a_scroll_view_takes_a_stack_on_its_own() {
    let one = ui(ScrollView::new(VStack::new((Text::new("a"), Text::new("b")))).height(200.0));
    let tuple = ui(ScrollView::new((VStack::new((Text::new("a"), Text::new("b"))),)).height(200.0));
    let rects =
        |ui: &Ui| ui.scene().primitives().iter().filter(|p| matches!(p, Primitive::Glyphs(_))).count();
    assert_eq!(rects(&one), rects(&tuple));
    assert_eq!(rects(&one), 2);
}

#[test]
fn a_background_keeps_the_column_growing_so_its_spacer_pushes() {
    let root = VStack::new((Text::new("top"), Spacer::new(), Text::new("foot").test_id("foot")))
        .grow(1.0)
        .background(ravenrs_style::Semantic::Surface);
    let mut ui = Ui::new(root, ravenrs_style::Theme::raven_dark());
    ui.set_viewport(ravenrs_core::Size::new(400.0, 880.0), 1.0);
    ui.update();
    let foot =
        ui.access_tree().nodes.iter().find(|n| n.name.as_deref() == Some("foot")).expect("the foot").bounds;
    assert!(foot.max_y() > 840.0, "the foot sits at the bottom of 880: {foot:?}");
}

#[test]
fn a_background_lets_the_scroll_view_inside_scroll() {
    let rows: Vec<Text> = (1..=60).map(|n| Text::new(format!("Row {n}"))).collect();
    let root = VStack::new((Text::new("bar"), ScrollView::new(rows)))
        .align(Align::Stretch)
        .grow(1.0)
        .background(ravenrs_style::Semantic::Canvas);
    let mut ui = Ui::new(root, ravenrs_style::Theme::raven_dark());
    ui.set_viewport(ravenrs_core::Size::new(400.0, 300.0), 1.0);
    ui.update();
    let shown = |ui: &mut Ui, name: &str| {
        let tree = ui.access_tree();
        let node = tree.nodes.iter().find(|n| n.name.as_deref() == Some(name)).expect("the node");
        (node.bounds, node.visible.height())
    };
    let bar = shown(&mut ui, "bar").0;
    assert!(shown(&mut ui, "Row 60").1 < 1.0, "the last row starts out of sight");
    ui.handle_event(&ravenrs_core::Event::Scroll {
        position: Point::new(200.0, 200.0),
        delta: Point::new(0.0, -9000.0),
    });
    ui.update();
    let (last, visible) = shown(&mut ui, "Row 60");
    assert!(visible > 1.0 && last.max_y() <= 301.0, "the last row ends at the window's foot: {last:?}");
    assert_eq!(shown(&mut ui, "bar").0, bar, "what is above the scroll view stays");
}
