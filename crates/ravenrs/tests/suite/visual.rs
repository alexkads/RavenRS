//! Visual regression tests: components are rendered on the GPU and compared
//! with reference images in `tests/golden/`.
//!
//! * A missing reference fails the test: passing would hide that nothing was compared (#1301).
//! * `RAVENRS_UPDATE_GOLDEN=1 cargo test -p ravenrs --test suite visual::` writes them,
//!   for a new case or after an intentional visual change; review the PNG diff before committing.
//! * Machines without a GPU adapter skip these tests.
//!
//! Comparison allows small per-pixel differences, since GPUs and drivers
//! rasterize anti-aliased edges slightly differently.

#![allow(clippy::expect_used, reason = "test helpers fail loudly")]

use std::collections::BTreeSet;
use std::path::PathBuf;

use ravenrs::prelude::*;
use ravenrs::render::{GpuContext, Renderer, wgpu};
use ravenrs::widgets::grid::Value;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Largest per-channel difference that still counts as the same pixel.
const CHANNEL_TOLERANCE: u8 = 24;
/// Share of pixels allowed to differ beyond the tolerance.
const MAX_DIFF_RATIO: f64 = 0.004;

fn gpu() -> Option<GpuContext> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    match pollster::block_on(GpuContext::new(&instance, None)) {
        Ok(gpu) => Some(gpu),
        Err(e) => {
            eprintln!("skipping visual test: {e}");
            None
        }
    }
}

fn render(gpu: &GpuContext, view: impl View + 'static, theme: Theme, size: Size) -> image::RgbaImage {
    let mut ui = Ui::new(view, theme);
    ui.set_viewport(size, 1.0);
    ui.update();
    ui.update();
    let (w, h) = (size.width as u32, size.height as u32);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("visual"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, FORMAT);
    renderer.render(ui.scene(), &view, (w, h), 1.0);
    let padded = (w * 4).div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: u64::from(padded * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    gpu.queue.submit(Some(encoder.finish()));
    let slice = buffer.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map readback"));
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("mapped range");
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * padded) as usize;
        pixels.extend_from_slice(&data[start..start + (w * 4) as usize]);
    }
    image::RgbaImage::from_raw(w, h, pixels).expect("image")
}

fn check(name: &str, actual: &image::RgbaImage) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let path = dir.join(format!("{name}.png"));
    let update = std::env::var_os("RAVENRS_UPDATE_GOLDEN").is_some();
    if update {
        actual.save(&path).expect("write golden");
        eprintln!("wrote reference {}", path.display());
        return;
    }
    if !path.exists() {
        let out = dir.join(format!("{name}.actual.png"));
        actual.save(&out).expect("write actual");
        panic!(
            "{name}: no reference to compare with; look at {}, then run again with \
             RAVENRS_UPDATE_GOLDEN=1 to write {} and commit it",
            out.display(),
            path.display()
        );
    }
    let expected = image::open(&path).expect("read golden").into_rgba8();
    assert_eq!(expected.dimensions(), actual.dimensions(), "{name}: size changed");
    let differing = expected
        .pixels()
        .zip(actual.pixels())
        .filter(|(a, b)| a.0.iter().zip(b.0.iter()).any(|(x, y)| x.abs_diff(*y) > CHANNEL_TOLERANCE))
        .count();
    let ratio = differing as f64 / f64::from(expected.width() * expected.height());
    if ratio > MAX_DIFF_RATIO {
        let out = dir.join(format!("{name}.actual.png"));
        actual.save(&out).expect("write actual");
        panic!(
            "{name}: {:.2}% of pixels differ from {} (limit {:.2}%); see {}",
            ratio * 100.0,
            path.display(),
            MAX_DIFF_RATIO * 100.0,
            out.display()
        );
    }
}

fn buttons() -> impl View {
    VStack::new((
        HStack::new((
            Button::new("Primary"),
            Button::new("Secondary").style(ButtonStyle::Secondary),
            Button::new("Ghost").style(ButtonStyle::Ghost),
            Button::new("Delete").style(ButtonStyle::Danger).icon(IconName::Trash2),
        ))
        .spacing(10.0),
        HStack::new((
            Button::new("Small").size(ButtonSize::Small),
            Button::new("Large").size(ButtonSize::Large).trailing_icon(IconName::ArrowRight),
            Button::new("Disabled").disabled(true),
            IconButton::new(IconName::Settings).style(ButtonStyle::Secondary),
        ))
        .spacing(10.0)
        .align(Align::Center),
    ))
    .spacing(14.0)
    .padding(20.0)
}

fn inputs() -> impl View {
    VStack::new((
        TextField::new(State::new("Ana Lima".to_string()).binding()).icon(IconName::User),
        TextField::new(State::new(String::new()).binding()).placeholder("Search…").icon(IconName::Search),
        HStack::new((
            Toggle::new(State::new(true).binding()).label("On"),
            Toggle::new(State::new(false).binding()).label("Off"),
            Checkbox::new("Checked", State::new(true).binding()),
            Checkbox::new("Unchecked", State::new(false).binding()),
        ))
        .spacing(16.0),
        Slider::new(State::new(0.35_f32).binding()),
        SegmentedControl::new(State::new(1).binding(), ["Day", "Week", "Month"]),
        RadioGroup::new(State::new(0).binding(), ["Starter", "Team"]),
    ))
    .spacing(14.0)
    .padding(20.0)
    .align(Align::Stretch)
}

fn cards_and_feedback() -> impl View {
    VStack::new((
        Card::new(Stat::new("Revenue", "R$ 128.450").delta("+12.4%", true)),
        Alert::new("Storage almost full", "You are using 92% of your quota.").tone(Tone::Warning),
        HStack::new((
            Badge::new("New").tone(Tone::Accent),
            Badge::new("Paid").tone(Tone::Success).icon(IconName::Check),
            Avatar::new("Ana Lima"),
            Kbd::new("⌘K"),
        ))
        .spacing(8.0)
        .align(Align::Center),
        ProgressBar::new(0.62),
    ))
    .spacing(14.0)
    .padding(20.0)
    .align(Align::Stretch)
}

fn calendar() -> impl View {
    let d = Date::new(2026, 10, 31).expect("date");
    VStack::new((
        Calendar::new(State::new(Some(Date::new(2026, 10, 14).expect("date"))).binding(), d).today(d),
    ))
    .padding(16.0)
}

fn data_grid() -> impl View {
    let rows = (0..12)
        .map(|i| {
            vec![
                Value::from(format!("Customer {i:02}")),
                Value::from(["Brazil", "Chile", "Peru"][i % 3]),
                Value::from((i * 37 % 100) as f64),
            ]
        })
        .collect();
    VStack::new((DataGrid::new(
        GridData::new(rows),
        [
            GridColumn::text("Customer"),
            GridColumn::text("Country"),
            GridColumn::number("Seats").summary(Summary::Sum),
        ],
    )
    .selection_mode(SelectionMode::Multiple)
    .selection(State::new(BTreeSet::from([1, 2])).binding())
    .sort_by(2, SortDirection::Descending)
    .height(380.0),))
    .padding(12.0)
}

fn ribbon() -> impl View {
    VStack::new((Ribbon::new()
        .app_menu("File", vec![MenuItem::new("Open")])
        .quick_access(RibbonItem::button("Save", IconName::Save))
        .page(
            RibbonPage::new("Home")
                .group(
                    RibbonGroup::new("Clipboard")
                        .item(RibbonItem::button("Paste", IconName::ClipboardPaste))
                        .item(RibbonItem::button("Cut", IconName::Scissors).small())
                        .item(RibbonItem::button("Copy", IconName::Copy).small()),
                )
                .group(RibbonGroup::new("Font").item(
                    RibbonItem::toggle("Bold", IconName::Bold, State::new(true).binding()).icon_only(),
                )),
        )
        .page(RibbonPage::new("Insert"))
        .page(RibbonPage::new("Layout").contextual("Table tools", Tone::Warning, true)),))
}

fn charts() -> impl View {
    let months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun"];
    let (first, second) =
        ([186.0, 305.0, 237.0, 73.0, 209.0, 214.0], [80.0, 200.0, 120.0, 190.0, 130.0, 140.0]);
    let chart = |kind| Chart::new(kind).categories(months).series("First", first).height(150.0);
    let padded = |view: Chart| Card::new(view).padding(10.0);
    Grid::new(
        3,
        (
            padded(chart(ChartKind::Area).series("Second", second).stack(ChartStack::Normal).gradient()),
            padded(chart(ChartKind::Bar).series("Second", second)),
            padded(chart(ChartKind::Line).dots().hide_legend()),
            padded(chart(ChartKind::Doughnut).hide_legend().center_text("1,224", "Total")),
            padded(chart(ChartKind::Radar).dots().hide_legend()),
            padded(chart(ChartKind::RadialBar).tracks().hide_legend()),
        ),
    )
    .spacing(8.0)
}

fn flow_canvas() -> impl View {
    let graph = State::new(
        FlowGraph::new()
            .node(
                FlowNode::new("sale", "trigger", "New sale", 0.0, 48.0)
                    .subtitle("Registers 1 and 2")
                    .port(FlowPort::output("out")),
            )
            .node(
                FlowNode::new("stock", "action", "Check stock", 264.0, 48.0)
                    .subtitle("For each item")
                    .port(FlowPort::input("in"))
                    .port(FlowPort::output("out")),
            )
            .node(
                FlowNode::new("enough", "condition", "Enough in stock?", 528.0, 48.0)
                    .port(FlowPort::input("in"))
                    .port(FlowPort::output("yes").side(PortSide::Bottom))
                    .port(FlowPort::output("no").side(PortSide::Bottom)),
            )
            .node(
                FlowNode::new("receipt", "action", "Issue receipt", 360.0, 240.0)
                    .port(FlowPort::input("in").side(PortSide::Top)),
            )
            .node(
                FlowNode::new("warn", "action", "Tell the manager", 624.0, 240.0)
                    .status(FlowNodeStatus::Warning("No chat chosen".into()))
                    .port(FlowPort::input("in").side(PortSide::Top)),
            )
            .edge(FlowEdge::new("e1", FlowEndpoint::new("sale", "out"), FlowEndpoint::new("stock", "in")))
            .edge(FlowEdge::new("e2", FlowEndpoint::new("stock", "out"), FlowEndpoint::new("enough", "in")))
            .edge(
                FlowEdge::new("e3", FlowEndpoint::new("enough", "yes"), FlowEndpoint::new("receipt", "in"))
                    .label("Yes"),
            )
            .edge(
                FlowEdge::new("e4", FlowEndpoint::new("enough", "no"), FlowEndpoint::new("warn", "in"))
                    .shape(EdgeShape::Step)
                    .label("No"),
            ),
    );
    let view = State::new(FlowViewport::at(Point::new(32.0, 24.0), 1.0));
    let selection = State::new(FlowSelection::node("stock"));
    FlowCanvas::new(graph.binding())
        .view(view.binding())
        .selection(selection.binding())
        .kind("trigger", FlowKind::new(IconName::Zap, "Trigger").tone(Semantic::Warning))
        .kind("action", FlowKind::new(IconName::Package, "Action"))
        .kind("condition", FlowKind::new(IconName::GitBranch, "Condition").tone(Semantic::Success))
        .size(900.0, 500.0)
}

macro_rules! visual {
    ($name:ident, $view:expr, $w:expr, $h:expr) => {
        #[test]
        fn $name() {
            let Some(gpu) = gpu() else { return };
            for (theme, suffix) in [(Theme::raven_dark(), "dark"), (Theme::raven_light(), "light")] {
                let img = render(&gpu, $view, theme, Size::new($w, $h));
                check(&format!("{}_{suffix}", stringify!($name)), &img);
            }
        }
    };
}

visual!(buttons_all_styles, buttons(), 520.0, 140.0);
visual!(inputs_and_choices, inputs(), 480.0, 420.0);
visual!(cards_alerts_badges, cards_and_feedback(), 480.0, 330.0);
visual!(calendar_month, calendar(), 300.0, 340.0);
visual!(data_grid_sorted_selected, data_grid(), 520.0, 404.0);
visual!(ribbon_home_page, ribbon(), 700.0, 160.0);
visual!(charts_of_every_family, charts(), 720.0, 500.0);
visual!(flow_canvas_selected_and_warned, flow_canvas(), 900.0, 500.0);

/// Raven Darkroom (#1287): the controls and the cards on its neutral grays, the panel lighter
/// than the canvas where a photo sits.
#[test]
fn darkroom_controls_and_cards() {
    let Some(gpu) = gpu() else { return };
    let img = render(&gpu, inputs(), Theme::raven_darkroom(), Size::new(480.0, 420.0));
    check("darkroom_inputs_and_choices", &img);
    let img = render(&gpu, cards_and_feedback(), Theme::raven_darkroom(), Size::new(480.0, 330.0));
    check("darkroom_cards_alerts_badges", &img);
    // The canvas has no tint: red, green and blue the same in the corner.
    let corner = img.get_pixel(1, 1).0;
    assert!(corner[0].abs_diff(corner[1]) <= 1 && corner[1].abs_diff(corner[2]) <= 1, "{corner:?}");
}
/// A panel of adjustments (#1287): sliders with their label in the same row, the tracks starting
/// together and the value at the right.
fn adjustments_panel() -> impl View {
    let row = |label: &'static str, value: f32| {
        Slider::new(State::new(value).binding())
            .range(-100.0, 100.0)
            .step(1.0)
            .neutral(0.0)
            .inline_label(label)
            .label_width(96.0)
            .show_value()
    };
    VStack::new((row("Exposure", 12.0), row("Contrast", -30.0), row("Film grain", 55.0)))
        .spacing(4.0)
        .padding(20.0)
        .align(Align::Stretch)
}

visual!(slider_inline_label_panel, adjustments_panel(), 420.0, 150.0);
/// A slideshow with the click of each change of slide marked on a track of its own (#1287).
fn timeline_with_marks() -> impl View {
    let slides = (0..4_u64)
        .map(|i| TimelineItem::new(i + 1, i * 5_000, 5_000, format!("Slide {}", i + 1)).tone(Tone::Accent));
    let clacks = (1..4_u64).map(|i| TimelineMarker { at_ms: i * 5_000, title: format!("Clack {i}") });
    Timeline::new(vec![
        TimelineTrack::new("Slides", 44.0, slides.collect()),
        TimelineTrack::new("Clack", 30.0, Vec::new()).marks(clacks.collect()),
    ])
    .pixels_per_second(24.0)
    .position_ms(7_000)
}

visual!(timeline_marks_on_a_track, timeline_with_marks(), 640.0, 110.0);
/// A strip of slides whose order people change (#1287), at rest: its cells and its frames.
fn reorderable_strip() -> impl View {
    let selected = State::new(std::collections::BTreeSet::from([2_usize]));
    Filmstrip::new(8, |cell: FilmstripCell| Text::new(format!("{}", cell.index + 1)))
        .cell_name(|index| format!("Slide {}", index + 1))
        .selection(selected.binding())
        .cell_width(64.0)
        .height(72.0)
        .reorderable(true)
        .on_reorder(|_, _| {})
}

visual!(filmstrip_reorderable, reorderable_strip(), 560.0, 72.0);
/// A frame of 640 by 360 that the app makes for the moment `ms`: a sky that darkens with a bar.
fn video_frame(ms: u64) -> Option<ImageData> {
    let t = (ms as f32 / 2_000.0).clamp(0.0, 1.0);
    ImageData::from_fn(640, 360, move |x, y| {
        if y > 330 && (x as f32) < 640.0 * t {
            Color::WHITE
        } else {
            Color::rgb(0.85 - 0.6 * t, 0.6 - 0.4 * t, 0.35 + 0.3 * t)
        }
    })
}

/// VideoPreview (#1287), paused at half a second: the frame fitted on the stage, the controls.
fn paused_preview() -> impl View {
    let position = State::new(500_u64);
    VStack::new((VideoPreview::new(2_000, video_frame).position_ms(position.binding()).height(220.0),))
        .padding(16.0)
}

visual!(video_preview_paused, paused_preview(), 520.0, 300.0);

/// VideoPreview (#1287): two seconds of frames of 640 points on the GPU make one texture, written
/// over frame after frame, and how many frames a second the screen shows is printed (for the card
/// of the component): `cargo test -p ravenrs --test suite visual::video_preview -- --nocapture`.
#[test]
fn video_preview_plays_on_one_texture() {
    let Some(gpu) = gpu() else { return };
    // Frames made once, as an engine that has them ready would give them.
    let frames: Vec<ImageData> = (0..48).filter_map(|i| video_frame(i * 1_000 / 24)).collect();
    let source = move |ms: u64| frames.get((ms * 24 / 1_000) as usize).cloned();
    let playing = State::new(true);
    let preview = VideoPreview::new(2_000, source).playing(playing.binding()).looping(true).height(360.0);
    let (w, h) = (680_u32, 440_u32);
    let mut ui = Ui::new(VStack::new((preview,)).padding(20.0), Theme::raven_dark());
    ui.set_viewport(Size::new(w as f32, h as f32), 1.0);
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("video"),
        size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    let mut renderer = Renderer::new(&gpu.device, &gpu.queue, FORMAT);
    ui.set_time(0.0);
    ui.update();
    let first = renderer.render(ui.scene(), &view, (w, h), 1.0).image_textures_created;
    let started = std::time::Instant::now();
    let mut shown = 0_u32;
    // Every frame of the video, twice over: 96 frames, each a new picture on the stage.
    for frame in 1..=96_u32 {
        ui.set_time(f64::from(frame) / 24.0);
        ui.update();
        renderer.render(ui.scene(), &view, (w, h), 1.0);
        shown += 1;
    }
    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let seconds = started.elapsed().as_secs_f64();
    let stats = renderer.render(ui.scene(), &view, (w, h), 1.0);
    assert_eq!(stats.image_textures_created, first, "no texture made after the first frame");
    eprintln!(
        "VideoPreview: {shown} frames of 640x360 in {seconds:.3} s = {:.0} frames a second",
        f64::from(shown) / seconds
    );
}
