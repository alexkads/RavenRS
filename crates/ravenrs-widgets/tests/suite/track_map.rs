//! `TrackMap`: a circuit made from stretches, without kerbs unless asked, heard as progress,
//! clicked by stretch, and telling the app when a sector closes.
#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Event, PathPaint, Point, PointerButton, Primitive, Rect, Role, Size};
use ravenrs_reactive::State;
use ravenrs_style::{Semantic, Theme};
use ravenrs_widgets::*;

fn lap(done: usize) -> Vec<TrackSegment> {
    (0..6)
        .map(|i| {
            let state = match i.cmp(&done) {
                std::cmp::Ordering::Less => SegmentState::Done,
                std::cmp::Ordering::Equal => SegmentState::Current,
                std::cmp::Ordering::Greater => SegmentState::Upcoming,
            };
            TrackSegment::new(1.0 + i as f32 * 0.2)
                .difficulty((i % 3) as f32 / 2.0)
                .seed(i as u32)
                .tone(Tone::Success)
                .label(format!("Sector {}", i + 1))
                .detail(format!("{} min", 5 + i))
                .state(state)
        })
        .collect()
}

fn ui(view: impl View + 'static) -> Ui {
    let mut ui = Ui::new(view, Theme::raven_dark());
    ui.set_viewport(Size::new(600.0, 300.0), 1.0);
    ui.set_time(1.0);
    ui.update();
    ui.update();
    ui
}

fn paths_in(ui: &Ui, color: ravenrs_core::Color) -> usize {
    ui.scene()
        .primitives()
        .iter()
        .filter(|p| matches!(p, Primitive::Path(path) if path.paint == PathPaint::Solid(color)))
        .count()
}

#[test]
fn kerbs_come_only_when_asked() {
    let danger = Theme::raven_dark().color(Semantic::Danger);
    let plain = ui(TrackMap::new(lap(2)).height(300.0));
    assert_eq!(paths_in(&plain, danger), 0, "no red kerb by default");
    let kerbs = ui(TrackMap::new(lap(2)).kerbs(true).height(300.0));
    assert!(paths_in(&kerbs, danger) > 0, "red kerbs when asked");
}

#[test]
fn screen_readers_hear_the_progress_and_the_sector_now() {
    let mut ui = ui(TrackMap::new(lap(2)).marker(2, 0.5).label("Session"));
    let tree = ui.access_tree();
    let track = tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("a progress indicator");
    assert_eq!(track.name.as_deref(), Some("Session"));
    assert!(
        track.value.as_deref().is_some_and(|v| v.contains("3/6") && v.contains("Sector 3: 7 min")),
        "{:?}",
        track.value
    );
    assert!(track.description.as_deref().is_some_and(|d| d.contains("Sector 6: 10 min")));
    let numeric = track.numeric.as_ref().expect("a number");
    assert!((numeric.value - 100.0 * 2.5 / 6.0).abs() < 0.01, "{numeric:?}");
}

/// Where the middle of stretch `segment` lands in a flat view filling `frame`.
fn middle_of(segment: usize, frame: Rect) -> Point {
    let track = track_layout(&lap(2), true);
    let p = track.point_at(segment, 0.5).point;
    let fit = (frame.width() / TRACK_FRAME.width).min(frame.height() / TRACK_FRAME.height);
    let offset = Point::new(
        frame.x() + (frame.width() - TRACK_FRAME.width * fit) / 2.0,
        frame.y() + (frame.height() - TRACK_FRAME.height * fit) / 2.0,
    );
    Point::new(offset.x + p.x * fit, offset.y + p.y * fit)
}

#[test]
fn a_click_on_a_stretch_says_which() {
    let clicked = Rc::new(RefCell::new(Vec::new()));
    let log = clicked.clone();
    let mut ui = ui(TrackMap::new(lap(2)).height(300.0).on_segment_click(move |s| log.borrow_mut().push(s)));
    let frame =
        ui.access_tree().nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("the track").bounds;
    for segment in [0, 3, 5] {
        let at = middle_of(segment, frame);
        ui.handle_event(&Event::PointerMove { position: at });
        ui.handle_event(&Event::PointerDown { position: at, button: PointerButton::Primary });
        ui.handle_event(&Event::PointerUp { position: at, button: PointerButton::Primary });
        ui.update();
    }
    assert_eq!(*clicked.borrow(), [0, 3, 5]);
}

/// A track whose progress comes from a state, as an app has it.
struct Session {
    done: State<usize>,
    log: Rc<RefCell<Vec<usize>>>,
}

impl View for Session {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let log = self.log.clone();
        cx.child(&TrackMap::new(lap(self.done.get())).on_sector_closed(move |s| log.borrow_mut().push(s)))
    }
}

#[test]
fn the_app_hears_each_sector_that_closes() {
    let done = State::new(1_usize);
    let closed = Rc::new(RefCell::new(Vec::new()));
    let mut ui = ui(Session { done: done.clone(), log: closed.clone() });
    done.set(3);
    ui.update();
    assert_eq!(*closed.borrow(), [1, 2]);
}

#[test]
fn still_it_draws_the_same_at_any_time() {
    let mut ui = ui(TrackMap::new(lap(2)).marker(2, 0.3).animated(false));
    let at = |ui: &mut Ui, t: f64| {
        ui.set_time(t);
        ui.update();
        format!("{:?}", ui.scene().primitives())
    };
    assert_eq!(at(&mut ui, 2.0), at(&mut ui, 9.3));
    let mut moving = self::ui(TrackMap::new(lap(2)).marker(2, 0.3));
    assert_ne!(at(&mut moving, 2.0), at(&mut moving, 9.3));
}

#[test]
fn the_track_and_its_points_take_only_the_theme_colors() {
    for file in ["track_map.rs", "track_geometry.rs", "particle.rs"] {
        let path = format!("{}/../ravenrs-widgets-charts/src/{file}", env!("CARGO_MANIFEST_DIR"));
        let code = std::fs::read_to_string(&path).expect("the source");
        for literal in ["Color::rgb", "Color::rgba", "Color::from_hex", "Color::hex", "Color::new("] {
            assert!(!code.contains(literal), "{file} has a color of its own: {literal}");
        }
    }
}

#[test]
fn the_wheel_scrolls_the_page_until_the_track_is_zoomed() {
    let zoom = State::new(ZoomView::fit());
    let track = TrackMap::new(lap(2)).height(200.0).label("Lap").zoom(zoom.binding());
    let mut ui = Ui::new(ScrollView::new((track, Spacer::new().min(900.0))), Theme::raven_dark());
    ui.set_viewport(Size::new(400.0, 300.0), 1.0);
    ui.update();
    let top = |ui: &mut Ui| {
        let tree = ui.access_tree();
        tree.nodes.iter().find(|n| n.name.as_deref() == Some("Lap")).expect("the track").bounds.y()
    };
    let wheel = |ui: &mut Ui| {
        ui.handle_event(&Event::Scroll { position: Point::new(200.0, 60.0), delta: Point::new(0.0, -40.0) });
        ui.update();
    };
    let start = top(&mut ui);
    wheel(&mut ui);
    assert!((top(&mut ui) - (start - 40.0)).abs() < 0.5, "the whole track shows: the page scrolls");
    assert_eq!(zoom.get(), ZoomView::fit(), "and the track stays as it was");
    ui.handle_event(&Event::Pinch { position: Point::new(200.0, 60.0), delta: 1.0 });
    ui.update();
    let (page, center) = (top(&mut ui), zoom.get().center);
    wheel(&mut ui);
    assert!((top(&mut ui) - page).abs() < 0.5, "zoomed, the page stays");
    assert_ne!(zoom.get().center, center, "and the track moves");
}

#[test]
fn it_grows_with_the_height_its_column_has_and_keeps_its_own_without_it() {
    let height = |map: TrackMap| {
        let column = VStack::new((map,)).align(ravenrs_layout::Align::Stretch).height(500.0);
        let mut ui =
            Ui::new(VStack::new((column,)).align(ravenrs_layout::Align::Stretch), Theme::raven_dark());
        ui.set_viewport(Size::new(600.0, 800.0), 1.0);
        ui.update();
        let tree = ui.access_tree();
        tree.nodes.iter().find(|n| n.role == Role::ProgressIndicator).expect("the track").bounds.height()
    };
    let map = || TrackMap::new(lap(2));
    assert_eq!(height(map()), 220.0);
    assert_eq!(height(map().grow(1.0)), 500.0);
    assert_eq!(height(map().grow(1.0).height(700.0)), 700.0, "never less than its height");
    for odd in [f32::NAN, f32::INFINITY, -1.0] {
        assert_eq!(height(map().grow(odd)), 220.0, "{odd} is no growth");
    }
}

#[test]
fn the_rain_falls_over_the_whole_of_a_track_that_grew() {
    let map = TrackMap::new(lap(2)).weather(Weather::Rain).grow(1.0);
    let column = VStack::new((map,)).align(ravenrs_layout::Align::Stretch).height(500.0);
    let mut ui = Ui::new(VStack::new((column,)).align(ravenrs_layout::Align::Stretch), Theme::raven_dark());
    ui.set_viewport(Size::new(600.0, 800.0), 1.0);
    ui.set_time(1.0);
    ui.update();
    let low = ui
        .scene()
        .primitives()
        .iter()
        .filter(|p| matches!(p, Primitive::Quad(q) if q.rect.width() < 2.0 && q.rect.y() > 400.0))
        .count();
    assert!(low > 10, "drops near the bottom: {low}");
}
