//! [`PageFan`]: real pages of rendered reports, spread like a hand of cards.

use std::cell::RefCell;
use std::rc::Rc;

use ravenrs_core::{Color, CursorIcon, Effect, Point, Quad, Rect, Role, Scene, Shadow};
use ravenrs_layout::{Axis, LayoutStyle};
use ravenrs_report::{Document, Page, paint_page};
use ravenrs_style::Semantic;
use ravenrs_text::TextSystem;
use ravenrs_widgets::{
    Badge, BuildCx, Motion, NodeId, Paint, ScrollLink, ScrollLinked, ScrollRange, Semantics, View,
};

/// One page of the fan: what it shows, what it is called and where a click goes.
#[derive(Clone, Debug)]
struct FanPage {
    page: Rc<Page>,
    label: String,
    url: String,
}

/// Pages of rendered reports spread like a hand of cards, each a sheet of paper with
/// its own soft shadow, turned around a point below the pile so they open in an arc.
/// They open as the fan scrolls into view; the page under the
/// pointer (or keyboard focus) comes to the front and lifts with an accent ring and a
/// deeper shadow while the others step back, its name and hint show in a caption under
/// the fan, and a click opens its address through [`ravenrs_widgets::Links`]. Each page is painted once at its size and
/// reused, so scrolling and hovering repaint nothing but positions.
///
/// ```
/// use ravenrs_report::{ReportEngine, samples};
/// use ravenrs_report_viewer::PageFan;
///
/// let invoice = ReportEngine::new().render(&samples::invoice(), &samples::invoice_data());
/// let fan = PageFan::new().page(&invoice, 0, "Invoice", "designer/");
/// ```
#[derive(Clone, Debug)]
pub struct PageFan {
    pages: Vec<FanPage>,
    width: f32,
    spread: f32,
    tilt: Option<f32>,
    hint: String,
}

impl Default for PageFan {
    fn default() -> Self {
        Self::new()
    }
}

impl PageFan {
    /// An empty fan of pages 260 pixels wide.
    pub fn new() -> Self {
        Self {
            pages: Vec::new(),
            width: 260.0,
            spread: 62.0,
            tilt: None,
            hint: "Open in the designer".to_owned(),
        }
    }

    /// Adds page `index` of `document`, called `label`, opening `url`. A page that does
    /// not exist is skipped. Pages are stacked back to front in the order added.
    pub fn page(
        mut self,
        document: &Document,
        index: usize,
        label: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        if let Some(page) = document.pages.get(index) {
            self.pages.push(FanPage { page: Rc::new(page.clone()), label: label.into(), url: url.into() });
        }
        self
    }

    /// The width of each page (260 by default); the height follows its paper.
    pub fn width(mut self, width: f32) -> Self {
        self.width = width.max(40.0);
        self
    }

    /// How far apart neighboring pages open (62 by default).
    pub fn spread(mut self, spread: f32) -> Self {
        self.spread = spread.max(0.0);
        self
    }

    /// How many degrees each page turns from its neighbor once the fan is open. By
    /// default it follows the spread (a ninth of it), so a narrow fan also tilts less;
    /// `0.0` lays the pages side by side without an arc.
    pub fn tilt(mut self, degrees: f32) -> Self {
        self.tilt = Some(degrees.clamp(0.0, 30.0));
        self
    }

    /// The words shown under a page in front, after its name.
    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = hint.into();
        self
    }
}

impl View for PageFan {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let count = self.pages.len();
        // The page in front, and whether keyboard focus (not the pointer) put it there.
        let front = cx.use_state(|| None::<(usize, bool)>);
        let lifted = match front.get() {
            Some((i, true)) => Some(i),
            // Leaving the fan with the pointer lets every page go back.
            Some((i, false)) if cx.is_hover_within() => Some(i),
            _ => None,
        };
        let cache = cx.use_state(|| Rc::new(RefCell::new(Pictures::default()))).get();
        let width = self.width;
        let tilt = self.tilt.unwrap_or(self.spread / 9.0).to_radians();
        // Where each page lies once open: its spot, its turn, and the box it covers.
        let arcs: Vec<Arc> = (0..count)
            .map(|i| {
                let page = &self.pages[i].page;
                let h = page.height / page.width.max(1.0) * width;
                let off = i as f32 - (count as f32 - 1.0) / 2.0;
                Arc::new(off * self.spread, width, h, off * tilt)
            })
            .collect();
        let (mut x0, mut y0, mut x1, mut y1) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        for a in &arcs {
            let b = a.bounds();
            (x0, y0, x1, y1) = (x0.min(b.x()), y0.min(b.y()), x1.max(b.max_x()), y1.max(b.max_y()));
        }
        // Room above for the page that lifts, and the caption under the lowest corner.
        let (pad_x, pad_top) = (8.0, 40.0);
        let caption_y = y1 - y0 + pad_top + 14.0;
        let total = Rect::new(0.0, 0.0, x1 - x0 + 2.0 * pad_x, caption_y + 30.0);
        let mut order: Vec<usize> = (0..count).filter(|i| Some(*i) != lifted).collect();
        order.extend(lifted);
        // The pointer picks a page by where it is along the fan, not by which page lies on
        // top there: each page owns the strip of it that shows, from its left edge to the
        // next page's, so sweeping right brings every page forward in turn instead of
        // jumping from the one in front to the last of the pile.
        let lefts: Rc<[f32]> = arcs.iter().map(|a| a.x - x0 + pad_x).collect();
        let mut children = Vec::with_capacity(count);
        for i in order {
            let page = &self.pages[i];
            let arc = arcs[i];
            let off = i as f32 - (count as f32 - 1.0) / 2.0;
            let card = Card {
                page: page.clone(),
                index: i,
                width,
                height: arc.height,
                lifted: lifted == Some(i),
                dimmed: lifted.is_some_and(|l| l != i),
                front: front.clone(),
                hint: self.hint.clone(),
                cache: cache.clone(),
                lefts: lefts.clone(),
            };
            // Closed, the pages sit in a pile in the middle, barely turned; they open into
            // the arc as the fan comes in.
            let closed = Effect::moved(-off * self.spread, -3.0 * i as f32)
                .then(arc.turned(off * 0.6f32.to_radians()));
            let open = arc.turned(arc.angle);
            let link = ScrollLink::keyframes([(0.0, closed), (1.0, open)]).range(ScrollRange::Enter);
            let placed =
                Placed { x: arc.x - x0 + pad_x, y: -y0 + pad_top, content: ScrollLinked::new(card, link) };
            children.push(cx.keyed_child(i as u64, &placed));
        }
        // The caption lives under the fan, on the page background, so it never covers
        // or hides behind a page.
        if let Some(i) = lifted {
            let caption = Placed {
                x: 0.0,
                y: caption_y,
                content: Caption {
                    width: total.width(),
                    text: format!("{} · {}", self.pages[i].label, self.hint),
                },
            };
            children.push(cx.keyed_child(u64::MAX, &caption));
        }
        cx.container(
            LayoutStyle {
                width: Some(total.width()),
                height: Some(total.height()),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &children,
            Paint::None,
        )
    }
}

/// The page whose strip holds `x`: the last page whose left edge is at or before it.
fn page_at(lefts: &[f32], x: f32) -> usize {
    lefts.iter().rposition(|left| *left <= x).unwrap_or(0)
}

/// A child placed at `(x, y)` inside its parent, out of the flow.
struct Placed<C> {
    x: f32,
    y: f32,
    content: C,
}

impl<C: View> View for Placed<C> {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let child = cx.child(&self.content);
        cx.container(
            LayoutStyle { absolute: Some((self.x, self.y)), ..LayoutStyle::stack(Axis::Vertical) },
            &[child],
            Paint::None,
        )
    }
}

/// One page of the open fan: laid at `x`, then turned by `angle` around a point below
/// its foot (a fifth of its height under the bottom edge), as a hand of cards opens.
#[derive(Clone, Copy, Debug)]
struct Arc {
    x: f32,
    width: f32,
    height: f32,
    angle: f32,
}

impl Arc {
    fn new(x: f32, width: f32, height: f32, angle: f32) -> Self {
        Self { x, width, height, angle }
    }

    /// From the page's center to the point it turns around.
    fn reach(&self) -> f32 {
        self.height * 0.7
    }

    /// The turn by `angle` around the point below the page, as an effect around the
    /// page's center (where effects pivot): the same turn plus the move it causes.
    fn turned(&self, angle: f32) -> Effect {
        let (sin, cos) = angle.sin_cos();
        let d = self.reach();
        Effect::moved(d * sin, d * (1.0 - cos)).then(Effect::rotated(angle))
    }

    /// The box the open page covers, laid at `(x, 0)`.
    fn bounds(&self) -> Rect {
        let e = self.turned(self.angle);
        let center = Point::new(self.x + self.width / 2.0, self.height / 2.0);
        let r = Rect::new(self.x, 0.0, self.width, self.height);
        let corners = [
            r.origin,
            Point::new(r.max_x(), r.y()),
            Point::new(r.max_x(), r.max_y()),
            Point::new(r.x(), r.max_y()),
        ]
        .map(|p| e.point(p, center));
        let (mut x0, mut y0, mut x1, mut y1) =
            (f32::INFINITY, f32::INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for c in corners {
            (x0, y0, x1, y1) = (x0.min(c.x), y0.min(c.y), x1.max(c.x), y1.max(c.y));
        }
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

/// The name and hint of the page in front, centered under the fan.
struct Caption {
    width: f32,
    text: String,
}

impl View for Caption {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let badge = cx.child(&Badge::new(self.text.clone()));
        cx.container(
            LayoutStyle {
                width: Some(self.width),
                align: ravenrs_layout::Align::Center,
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[badge],
            Paint::None,
        )
    }
}

/// How much the pages behind the one in front step back.
const DIM: Color = Color::rgba(0.04, 0.05, 0.07, 0.22);

/// Page pictures painted once, by page and width.
#[derive(Default)]
struct Pictures {
    text: Option<TextSystem>,
    scenes: Vec<(usize, u32, Rc<Scene>)>,
}

impl Pictures {
    fn get(&mut self, index: usize, page: &Page, width: f32) -> Rc<Scene> {
        let key = width.to_bits();
        if let Some((_, _, scene)) = self.scenes.iter().find(|(i, w, _)| *i == index && *w == key) {
            return scene.clone();
        }
        let mut scene = Scene::new();
        paint_page(
            page,
            self.text.get_or_insert_with(TextSystem::new),
            &mut scene,
            Point::ZERO,
            width / page.width.max(1.0),
        );
        let scene = Rc::new(scene);
        self.scenes.push((index, key, scene.clone()));
        scene
    }
}

struct Card {
    page: FanPage,
    index: usize,
    width: f32,
    height: f32,
    lifted: bool,
    dimmed: bool,
    front: ravenrs_reactive::State<Option<(usize, bool)>>,
    hint: String,
    cache: Rc<RefCell<Pictures>>,
    /// Where each page's left edge lies in the fan, for picking a page by its strip.
    lefts: Rc<[f32]>,
}

impl View for Card {
    fn build(&self, cx: &mut BuildCx<'_>) -> NodeId {
        let theme = *cx.theme();
        let picture = self.cache.borrow_mut().get(self.index, &self.page.page, self.width);
        let (lifted, dimmed) = (self.lifted, self.dimmed);
        let ring = theme.color(Semantic::Accent);
        let paint = Paint::Custom(Rc::new(move |frame: Rect, scene: &mut Scene| {
            // The sheet and its shadow go first, under the page: a shadow drawn on top
            // would grey the page itself.
            let shadow = if lifted { Shadow::raised() } else { Shadow::soft() };
            scene.push_quad(Quad::new(frame, Color::WHITE).shadow(shadow));
            let start = scene.len();
            scene.extend_from_slice(picture.primitives());
            scene.apply_effect(start..scene.len(), Effect::moved(frame.x(), frame.y()), Point::ZERO);
            if dimmed {
                scene.push_quad(Quad::new(frame, DIM));
            }
            if lifted {
                scene.push_quad(Quad::new(frame, Color::TRANSPARENT).border(2.0, ring));
            }
        }));
        let page = cx.container(
            LayoutStyle {
                width: Some(self.width),
                height: Some(self.height),
                ..LayoutStyle::stack(Axis::Vertical)
            },
            &[],
            paint,
        );
        let node = cx.container(LayoutStyle::stack(Axis::Vertical), &[page], Paint::None);
        let lift = if lifted { Effect::moved(0.0, -22.0).with_scale(1.06) } else { Effect::IDENTITY };
        cx.motion(node, Motion::new().effect(lift, theme.motion.snappy));
        let (links, url) = (cx.links(), self.page.url.clone());
        cx.on_click(node, Rc::new(move || links.open(&url)));
        let (front, index, lefts) = (self.front.clone(), self.index, self.lefts.clone());
        cx.on_pointer_move(
            node,
            Rc::new(move |at: Point, frame: Rect| {
                // Layout frames ignore the turn and the lift, so the fan's left edge is exact.
                let fan_x = frame.x() - lefts[index];
                let pick = page_at(&lefts, at.x - fan_x);
                if front.get() != Some((pick, false)) {
                    front.set(Some((pick, false)));
                }
            }),
        );
        let by_focus = Some((self.index, true));
        if cx.is_focused() && self.front.get() != by_focus {
            self.front.set(by_focus);
        } else if !cx.is_focused() && self.front.get() == by_focus {
            self.front.set(None);
        }
        cx.semantics(node, Semantics::new(Role::Link).name(format!("{}. {}", self.page.label, self.hint)));
        cx.focusable(node, 10.0);
        cx.cursor(node, CursorIcon::Pointer);
        node
    }
}
