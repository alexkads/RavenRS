//! Design tokens and themes.
//!
//! Every value here mirrors `docs/design-system/tokens.json`, the source of truth
//! that is also published as the RavenRS design system. Components never hard-code
//! colors or sizes: they ask the [`Theme`] for a semantic token.

mod tokens;

use ravenrs_animation::Transition;
use ravenrs_core::{Color, Insets, Point, Shadow};

/// Semantic color roles. Widgets refer to roles, never to raw colors, so every
/// component follows the active theme.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Semantic {
    /// `bg-000`: the canvas behind everything.
    Canvas,
    /// `bg-100`: panels and sidebars.
    Surface,
    /// `bg-200`: cards.
    SurfaceElevated,
    /// `bg-300`: control fills.
    Control,
    /// `border`: hairlines, dividers and the outline of cards.
    Border,
    /// `control-border`: the outline of a field or control at rest, at least 3:1 against
    /// `bg-000`, `bg-100` and `bg-200`, so it can be found without hovering or focusing it.
    ControlBorder,
    /// `ink`: primary text and icons.
    Ink,
    /// `ink-muted`: secondary text, captions and placeholders.
    InkMuted,
    /// `accent`: primary actions and selection.
    Accent,
    /// `accent-hover`: accent fill while hovered.
    AccentHover,
    /// `accent-pressed`: accent fill while pressed.
    AccentPressed,
    /// `on-accent`: text and icons drawn on an accent fill.
    OnAccent,
    /// `focus-ring`: keyboard focus indicator.
    FocusRing,
    /// `success`: positive status.
    Success,
    /// `warning`: cautionary status.
    Warning,
    /// `danger`: errors and destructive actions.
    Danger,
    /// `scrim`: the dimmed backdrop behind dialogs and sheets, the same in every theme.
    Scrim,
    /// `chart-1`: the first series of a chart, the theme's accent.
    Chart1,
    /// `chart-2`: the second series of a chart.
    Chart2,
    /// `chart-3`: the third series of a chart.
    Chart3,
    /// `chart-4`: the fourth series of a chart.
    Chart4,
    /// `chart-5`: the fifth series of a chart.
    Chart5,
    /// `chart-grid`: the gridlines of a chart.
    ChartGrid,
    /// `guide`: the lines a dragged shape snaps to, kept apart from the accent of the
    /// selection.
    Guide,
    /// `accent-soft`: the accent taken toward the focus ring, so it reads as small text, a dot or
    /// an icon where the fill of a button would be too dark. It is the color of `Tone::Accent`.
    AccentSoft,
    /// `highlight`: what is happening right now, apart from the accent of actions and selection
    /// and from the status colors.
    Highlight,
    /// `track`: the part of a ring, a bar or a dial still to fill, and neutral details of a
    /// drawing. Stronger than `border`; a decoration, never the only cue.
    Track,
}

/// How far `accent-soft` goes from the focus ring to the accent.
const ACCENT_SOFT_TOWARD_ACCENT: f32 = 0.35;
/// How far `track` goes from the border to the ink.
const TRACK_TOWARD_INK: f32 = 0.2;

/// The color tokens of one theme.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Palette {
    /// `bg-000`: the canvas behind everything.
    pub bg_000: Color,
    /// `bg-100`: panels and sidebars.
    pub bg_100: Color,
    /// `bg-200`: cards.
    pub bg_200: Color,
    /// `bg-300`: control fills.
    pub bg_300: Color,
    /// `border`: hairlines, dividers and the outline of cards.
    pub border: Color,
    /// `control-border`: the outline of a field or control at rest, at least 3:1 against the
    /// backgrounds.
    pub control_border: Color,
    /// `ink`: primary text and icons.
    pub ink: Color,
    /// `ink-muted`: secondary text, captions and placeholders.
    pub ink_muted: Color,
    /// `accent`: primary actions and selection.
    pub accent: Color,
    /// `accent-hover`: accent fill while hovered.
    pub accent_hover: Color,
    /// `accent-pressed`: accent fill while pressed.
    pub accent_pressed: Color,
    /// `on-accent`: text and icons drawn on an accent fill.
    pub on_accent: Color,
    /// `focus-ring`: keyboard focus indicator.
    pub focus_ring: Color,
    /// `success`: positive status.
    pub success: Color,
    /// `warning`: cautionary status.
    pub warning: Color,
    /// `danger`: errors and destructive actions.
    pub danger: Color,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Palette {
    /// Resolves a semantic role to this palette's color.
    pub fn get(&self, role: Semantic) -> Color {
        match role {
            Semantic::Canvas => self.bg_000,
            Semantic::Surface => self.bg_100,
            Semantic::SurfaceElevated => self.bg_200,
            Semantic::Control => self.bg_300,
            Semantic::Border => self.border,
            Semantic::ControlBorder => self.control_border,
            Semantic::Ink => self.ink,
            Semantic::InkMuted => self.ink_muted,
            Semantic::Accent => self.accent,
            Semantic::AccentHover => self.accent_hover,
            Semantic::AccentPressed => self.accent_pressed,
            Semantic::OnAccent => self.on_accent,
            Semantic::FocusRing => self.focus_ring,
            Semantic::Success => self.success,
            Semantic::Warning => self.warning,
            Semantic::Danger => self.danger,
            Semantic::Scrim => Color::rgba(0.0, 0.0, 0.0, 0.5),
            Semantic::Chart1 => self.accent,
            Semantic::Chart2 => self.chart_color(0x0f9f8f, 0x2dd4bf),
            Semantic::Chart3 => self.chart_color(0x8b5cf6, 0xa78bfa),
            Semantic::Chart4 => self.chart_color(0xe08a00, 0xfbbf24),
            Semantic::Chart5 => self.chart_color(0xdb2777, 0xf472b6),
            Semantic::ChartGrid => self.border,
            // Magenta on any ground, unlike the blues of the accent and the focus ring.
            Semantic::Guide => self.chart_color(0xdb2777, 0xf472b6),
            Semantic::AccentSoft => self.focus_ring.lerp(self.accent, ACCENT_SOFT_TOWARD_ACCENT),
            // Orange, between the amber of a warning and the red of a danger.
            Semantic::Highlight => self.chart_color(0xc2410c, 0xff8a4c),
            Semantic::Track => self.border.lerp(self.ink, TRACK_TOWARD_INK),
        }
    }

    /// A series color: none of them means anything, unlike the status colors, and
    /// each theme needs its own to read on its background. Ink tells them apart.
    fn chart_color(&self, on_light: u32, on_dark: u32) -> Color {
        let on_dark_theme = self.ink.r + self.ink.g + self.ink.b > 1.5;
        let rgb = if on_dark_theme { on_dark } else { on_light };
        let channel = |shift: u32| ((rgb >> shift) & 0xff) as f32 / 255.0;
        Color::rgba(channel(16), channel(8), channel(0), 1.0)
    }
}

/// Font weight on the CSS 1–1000 scale.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Weight(pub f32);

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Weight {
    /// Regular weight (400).
    pub const REGULAR: Self = Self(400.0);
    /// Medium weight (500).
    pub const MEDIUM: Self = Self(500.0);
    /// Semibold weight (600).
    pub const SEMIBOLD: Self = Self(600.0);
    /// Bold weight (700).
    pub const BOLD: Self = Self(700.0);
}

/// One step of the type scale.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct TypeStyle {
    /// Font size in logical pixels.
    pub size: f32,
    /// Line height in logical pixels.
    pub line_height: f32,
    /// Font weight.
    pub weight: Weight,
    /// Extra space between characters in logical pixels; may be negative.
    pub letter_spacing: f32,
}

/// Named steps of the type scale.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum TextStyle {
    /// Large dashboard numbers (42px).
    Metric,
    /// Page and hero headings (32px).
    Display,
    /// Section titles (22px).
    Title,
    /// Emphasized headings inside content (17px).
    Headline,
    /// Default running text (15px).
    #[default]
    Body,
    /// Secondary, denser text (13px).
    Callout,
    /// Small labels and metadata (12px).
    Caption,
    /// The short line over a title that says what it belongs to (11px, spaced out). It is meant
    /// for capitals, which the text brings itself: a style does not change the letters.
    Overline,
}

/// The type scale: one [`TypeStyle`] per [`TextStyle`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Typography {
    /// Style for [`TextStyle::Metric`].
    pub metric: TypeStyle,
    /// Style for [`TextStyle::Display`].
    pub display: TypeStyle,
    /// Style for [`TextStyle::Title`].
    pub title: TypeStyle,
    /// Style for [`TextStyle::Headline`].
    pub headline: TypeStyle,
    /// Style for [`TextStyle::Body`].
    pub body: TypeStyle,
    /// Style for [`TextStyle::Callout`].
    pub callout: TypeStyle,
    /// Style for [`TextStyle::Caption`].
    pub caption: TypeStyle,
    /// Style for [`TextStyle::Overline`].
    pub overline: TypeStyle,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Typography {
    /// Returns the type style for a named step.
    pub fn get(&self, style: TextStyle) -> TypeStyle {
        match style {
            TextStyle::Metric => self.metric,
            TextStyle::Display => self.display,
            TextStyle::Title => self.title,
            TextStyle::Headline => self.headline,
            TextStyle::Body => self.body,
            TextStyle::Callout => self.callout,
            TextStyle::Caption => self.caption,
            TextStyle::Overline => self.overline,
        }
    }
}

const fn ts(size: f32, line_height: f32, weight: Weight, letter_spacing: f32) -> TypeStyle {
    TypeStyle { size, line_height, weight, letter_spacing }
}

/// The type scale shared by all themes (Inter, 400 and 600).
pub const TYPOGRAPHY: Typography = Typography {
    metric: ts(42.0, 48.0, Weight::SEMIBOLD, -0.5),
    display: ts(32.0, 38.0, Weight::SEMIBOLD, -0.3),
    title: ts(22.0, 28.0, Weight::SEMIBOLD, 0.0),
    headline: ts(17.0, 24.0, Weight::SEMIBOLD, 0.0),
    body: ts(15.0, 22.0, Weight::REGULAR, 0.0),
    callout: ts(13.0, 18.0, Weight::REGULAR, 0.0),
    caption: ts(12.0, 16.0, Weight::SEMIBOLD, 0.4),
    overline: ts(11.0, 16.0, Weight::SEMIBOLD, 1.0),
};

/// The 4px spacing grid (`space-*` tokens).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Spacing {
    /// `space-1`: 4 logical pixels.
    pub s1: f32,
    /// `space-2`: 8 logical pixels.
    pub s2: f32,
    /// `space-3`: 12 logical pixels.
    pub s3: f32,
    /// `space-4`: 16 logical pixels.
    pub s4: f32,
    /// `space-5`: 20 logical pixels.
    pub s5: f32,
    /// `space-6`: 24 logical pixels.
    pub s6: f32,
    /// `space-8`: 32 logical pixels.
    pub s8: f32,
    /// `space-12`: 48 logical pixels.
    pub s12: f32,
}

/// The spacing scale shared by all themes.
pub const SPACING: Spacing =
    Spacing { s1: 4.0, s2: 8.0, s3: 12.0, s4: 16.0, s5: 20.0, s6: 24.0, s8: 32.0, s12: 48.0 };

/// Corner radii (`radius-*` tokens).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Radii {
    /// `radius-sm`: small controls, in logical pixels.
    pub sm: f32,
    /// `radius-md`: buttons and inputs, in logical pixels.
    pub md: f32,
    /// `radius-lg`: cards, in logical pixels.
    pub lg: f32,
    /// `radius-xl`: sheets and large panels, in logical pixels.
    pub xl: f32,
    /// `radius-full`: pill and circle shapes.
    pub full: f32,
}

/// The corner radii shared by all themes.
pub const RADII: Radii = Radii { sm: 6.0, md: 10.0, lg: 16.0, xl: 24.0, full: 9999.0 };

/// Shadow tokens (`shadow-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Elevation {
    /// `shadow-soft`: cards and resting surfaces.
    pub soft: Shadow,
    /// `shadow-raised`: popovers, menus and dialogs.
    pub raised: Shadow,
}

/// What surfaces are made of. Glass surfaces are translucent and ask the
/// renderer for a backdrop blur where available.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Material {
    /// Opaque fills.
    Solid,
    /// Translucent fills with backdrop blur where supported.
    Glass,
}

/// Interaction sizing and motion preferences that components must respect.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Interaction {
    /// Minimum control height for pointer input.
    pub min_target: f32,
    /// Width of the keyboard focus ring.
    pub focus_ring_width: f32,
    /// Gap between a control and its focus ring.
    pub focus_ring_offset: f32,
    /// When true, components skip non-essential motion.
    pub reduced_motion: bool,
}

/// How much room the components of a screen take. [`Theme::density`] sets it for all of them, and
/// the ones that have a compact look of their own (`List::dense`, `Card::compact`,
/// `Stat::compact`) can take it one by one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum Density {
    /// The usual room.
    #[default]
    Comfortable,
    /// Less room around the same content, for a narrow panel or a screen full of numbers.
    Compact,
}

/// The window widths where a screen changes its layout, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Breakpoints {
    /// Windows narrower than this are [`SizeClass::Compact`]: a phone, a side panel.
    pub compact: f32,
    /// Windows narrower than this, and not compact, are [`SizeClass::Medium`]; wider ones are
    /// [`SizeClass::Expanded`].
    pub medium: f32,
    /// Windows narrower than this stack the areas of a `Footer`.
    pub footer: f32,
}

/// The breakpoints shared by all themes.
pub const BREAKPOINTS: Breakpoints = Breakpoints { compact: 600.0, medium: 840.0, footer: 640.0 };

/// How wide a window is, for a screen to choose its layout; [`Theme::size_class`] says which.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "variants"))]
pub enum SizeClass {
    /// One column: a phone, a side panel.
    Compact,
    /// Room for a little more: a tablet held upright, half of a screen.
    Medium,
    /// Room for columns side by side: a desktop window.
    Expanded,
}

/// Motion tokens: how long things take and how they move.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct MotionTokens {
    /// Hover, press and focus color (`duration-fast`).
    pub fast: Transition,
    /// Small layout and opacity changes (`duration-base`).
    pub base: Transition,
    /// Panels and sheets entering, by time (`duration-slow`).
    pub slow: Transition,
    /// Things changing place or size (`spring-snappy`).
    pub snappy: Transition,
    /// Panels and sheets, by physics (`spring-gentle`).
    pub gentle: Transition,
    /// A chart's data drawing in (`duration-draw`).
    pub draw_in: Transition,
}

/// A complete theme: palette plus the shared scales.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct Theme {
    /// Display name, e.g. `"Raven Dark"`. A theme of an application's own has its own name; one
    /// read from tokens gets the `"name"` there.
    pub name: &'static str,
    /// The name of the built-in theme this one starts from: its tokens are kept and read as what
    /// differs from that one. A theme made with `..Theme::raven_light()` inherits it.
    pub based_on: &'static str,
    /// Color tokens.
    pub palette: Palette,
    /// Type scale.
    pub typography: Typography,
    /// Spacing scale.
    pub spacing: Spacing,
    /// Corner radii.
    pub radii: Radii,
    /// Shadow tokens.
    pub elevation: Elevation,
    /// Surface material.
    pub material: Material,
    /// Interaction sizing and motion preferences.
    pub interaction: Interaction,
    /// Motion tokens.
    pub motion: MotionTokens,
    /// The colors of the second to fifth series of a chart, when the theme chooses them.
    pub charts: ChartSeries,
    /// The colors of `highlight` and `track`, when the theme chooses them.
    pub marks: MarkColors,
    /// How much room components take.
    pub density: Density,
    /// The window widths where a screen changes its layout.
    pub breakpoints: Breakpoints,
}

/// The colors a theme chooses for the series of a chart after the first, which is its accent.
/// Each one left as `None` follows [`Palette`], which picks one for light or dark grounds; a theme
/// whose accent is close to one of those can choose others here, or in its tokens as `chart-2` to
/// `chart-5`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct ChartSeries {
    /// `chart-2` to `chart-5`, in order.
    pub series: [Option<Color>; 4],
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl ChartSeries {
    /// The roles a theme can choose here.
    pub const ROLES: [Semantic; 4] = [Semantic::Chart2, Semantic::Chart3, Semantic::Chart4, Semantic::Chart5];

    /// The color chosen for `role`, if it is a series here and one was chosen.
    pub fn get(&self, role: Semantic) -> Option<Color> {
        Self::ROLES.iter().position(|r| *r == role).and_then(|index| self.series[index])
    }

    /// Chooses the color of `role`; nothing happens for a role that is not a series here.
    pub fn set(&mut self, role: Semantic, color: Color) {
        if let Some(index) = Self::ROLES.iter().position(|r| *r == role) {
            self.series[index] = Some(color);
        }
    }
}

/// The colors a theme chooses for what it points out: `highlight` and `track`. Each one left as
/// `None` follows [`Palette`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "live", ravenrs_live::expose(part = "fields"))]
pub struct MarkColors {
    /// `highlight`: what is happening right now.
    pub highlight: Option<Color>,
    /// `track`: the part of a ring or a bar still to fill.
    pub track: Option<Color>,
}

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl MarkColors {
    /// The roles a theme can choose here.
    pub const ROLES: [Semantic; 2] = [Semantic::Highlight, Semantic::Track];

    /// The color chosen for `role`, if it is one of these and one was chosen.
    pub fn get(&self, role: Semantic) -> Option<Color> {
        match role {
            Semantic::Highlight => self.highlight,
            Semantic::Track => self.track,
            _ => None,
        }
    }

    /// Chooses the color of `role`; nothing happens for a role that is not one of these.
    pub fn set(&mut self, role: Semantic, color: Color) {
        match role {
            Semantic::Highlight => self.highlight = Some(color),
            Semantic::Track => self.track = Some(color),
            _ => {}
        }
    }
}

const INTERACTION: Interaction =
    Interaction { min_target: 40.0, focus_ring_width: 2.0, focus_ring_offset: 3.0, reduced_motion: false };

const MOTION: MotionTokens = MotionTokens {
    fast: Transition::fast(),
    base: Transition::base(),
    slow: Transition::slow(),
    snappy: Transition::snappy(),
    gentle: Transition::gentle(),
    draw_in: Transition::draw_in(),
};

const fn shadow(y: f32, blur: f32, color: Color) -> Shadow {
    Shadow { offset: Point::new(0.0, y), blur, color }
}

/// Padding of a card in [`Density::Compact`].
const COMPACT_CARD_PADDING: f32 = 10.0;

/// The least opacity of what floats over the content (#978): the text of a dialog stays
/// readable over any screen behind it.
pub const FLOATING_OPACITY: f32 = 0.92;

#[cfg_attr(feature = "live", ravenrs_live::expose)]
impl Theme {
    /// The default theme: deep neutrals with a single blue-violet accent.
    pub const fn raven_dark() -> Self {
        Self {
            name: "Raven Dark",
            based_on: "Raven Dark",
            palette: Palette {
                bg_000: Color::hex(0x0b0d12),
                bg_100: Color::hex(0x12151c),
                bg_200: Color::hex(0x181c25),
                bg_300: Color::hex(0x222734),
                border: Color::hex(0x2a3040),
                control_border: Color::hex(0x646e86),
                ink: Color::hex(0xeef1f7),
                ink_muted: Color::hex(0x9aa3b5),
                accent: Color::hex(0x4c66ee),
                accent_hover: Color::hex(0x5f78f5),
                accent_pressed: Color::hex(0x3e55d6),
                on_accent: Color::hex(0xffffff),
                focus_ring: Color::hex(0x9db0ff),
                success: Color::hex(0x3fb984),
                warning: Color::hex(0xe8a23a),
                danger: Color::hex(0xef5b5b),
            },
            typography: TYPOGRAPHY,
            spacing: SPACING,
            radii: RADII,
            elevation: Elevation {
                soft: shadow(8.0, 24.0, Color::rgba(0.0, 0.0, 0.0, 0.35)),
                raised: shadow(16.0, 40.0, Color::rgba(0.0, 0.0, 0.0, 0.45)),
            },
            material: Material::Solid,
            interaction: INTERACTION,
            motion: MOTION,
            charts: ChartSeries { series: [None; 4] },
            marks: MarkColors { highlight: None, track: None },
            density: Density::Comfortable,
            breakpoints: BREAKPOINTS,
        }
    }

    /// Light theme: near-white surfaces with the same blue-violet accent.
    pub const fn raven_light() -> Self {
        Self {
            name: "Raven Light",
            based_on: "Raven Light",
            palette: Palette {
                bg_000: Color::hex(0xf4f5f8),
                bg_100: Color::hex(0xffffff),
                bg_200: Color::hex(0xffffff),
                bg_300: Color::hex(0xebedf2),
                border: Color::hex(0xdadde5),
                control_border: Color::hex(0x7d8597),
                ink: Color::hex(0x12151c),
                ink_muted: Color::hex(0x5a6375),
                accent: Color::hex(0x3f57db),
                accent_hover: Color::hex(0x4a62e3),
                accent_pressed: Color::hex(0x3348bf),
                on_accent: Color::hex(0xffffff),
                focus_ring: Color::hex(0x3f57db),
                success: Color::hex(0x1f8a5b),
                warning: Color::hex(0xb26a00),
                danger: Color::hex(0xc93434),
            },
            typography: TYPOGRAPHY,
            spacing: SPACING,
            radii: RADII,
            elevation: Elevation {
                soft: shadow(6.0, 20.0, Color::rgba(17.0 / 255.0, 24.0 / 255.0, 39.0 / 255.0, 0.08)),
                raised: shadow(12.0, 32.0, Color::rgba(17.0 / 255.0, 24.0 / 255.0, 39.0 / 255.0, 0.14)),
            },
            material: Material::Solid,
            interaction: INTERACTION,
            motion: MOTION,
            charts: ChartSeries { series: [None; 4] },
            marks: MarkColors { highlight: None, track: None },
            density: Density::Comfortable,
            breakpoints: BREAKPOINTS,
        }
    }

    /// Translucent surfaces over a deep canvas. Until the compositor's backdrop
    /// blur lands, glass surfaces render as their translucent fill.
    pub const fn raven_glass() -> Self {
        Self {
            name: "Raven Glass",
            based_on: "Raven Glass",
            palette: Palette {
                bg_000: Color::hex(0x0a0e1a),
                bg_100: Color::hex_alpha(0xffffff0f),
                bg_200: Color::hex_alpha(0xffffff1a),
                bg_300: Color::hex_alpha(0xffffff24),
                border: Color::hex_alpha(0xffffff2e),
                control_border: Color::hex_alpha(0xffffff70),
                ink: Color::hex(0xf5f7ff),
                ink_muted: Color::hex(0xb4bdd3),
                accent: Color::hex(0x4c66ee),
                accent_hover: Color::hex(0x5f78f5),
                accent_pressed: Color::hex(0x3e55d6),
                on_accent: Color::hex(0xffffff),
                focus_ring: Color::hex(0x9db0ff),
                success: Color::hex(0x3fb984),
                warning: Color::hex(0xe8a23a),
                danger: Color::hex(0xef5b5b),
            },
            typography: TYPOGRAPHY,
            spacing: SPACING,
            radii: RADII,
            elevation: Elevation {
                soft: shadow(8.0, 32.0, Color::rgba(0.0, 0.0, 0.0, 0.30)),
                raised: shadow(16.0, 48.0, Color::rgba(0.0, 0.0, 0.0, 0.40)),
            },
            material: Material::Glass,
            interaction: INTERACTION,
            motion: MOTION,
            charts: ChartSeries { series: [None; 4] },
            marks: MarkColors { highlight: None, track: None },
            density: Density::Comfortable,
            breakpoints: BREAKPOINTS,
        }
    }

    /// A darkroom for looking at photos: neutral grays with no tint, so the colors of a picture
    /// are not pulled by the room around it. The canvas, where the photo sits, is the darkest
    /// surface; panels and cards are lighter than it. The accent is the one of
    /// [`raven_dark`](Self::raven_dark).
    ///
    /// ```
    /// use ravenrs_style::{Semantic, Theme};
    ///
    /// let room = Theme::raven_darkroom();
    /// assert_eq!(room.color(Semantic::Accent), Theme::raven_dark().color(Semantic::Accent));
    /// assert!(room.palette.bg_100.luminance() > room.palette.bg_000.luminance());
    /// ```
    pub const fn raven_darkroom() -> Self {
        let dark = Self::raven_dark();
        Self {
            name: "Raven Darkroom",
            based_on: "Raven Darkroom",
            palette: Palette {
                bg_000: Color::hex(0x0f0f0f),
                bg_100: Color::hex(0x1a1a1a),
                bg_200: Color::hex(0x212121),
                bg_300: Color::hex(0x2c2c2c),
                border: Color::hex(0x343434),
                control_border: Color::hex(0x707070),
                ink: Color::hex(0xededed),
                ink_muted: Color::hex(0xa3a3a3),
                ..dark.palette
            },
            ..dark
        }
    }

    /// Resolves a semantic color role in this theme.
    ///
    /// ```
    /// use ravenrs_style::{Semantic, Theme};
    ///
    /// let theme = Theme::raven_dark();
    /// assert_eq!(theme.color(Semantic::Accent), theme.palette.accent);
    /// ```
    pub fn color(&self, role: Semantic) -> Color {
        self.charts.get(role).or_else(|| self.marks.get(role)).unwrap_or_else(|| self.palette.get(role))
    }

    /// The surface of what floats over the content: dialogs, menus, popovers, sheets, toasts and
    /// floating bars. It is the elevated surface, made nearly opaque when it is see-through (the
    /// glass themes): the renderer does not blur what lies behind yet, and a light veil over a
    /// full screen lets that screen cross the text (#978). Cards in the page keep
    /// [`Semantic::SurfaceElevated`] as it is.
    pub fn floating_surface(&self) -> Color {
        let raised = self.color(Semantic::SurfaceElevated);
        if raised.a >= FLOATING_OPACITY {
            return raised;
        }
        // The veil over the theme's own canvas, as a blur would show it over a calm backdrop.
        let under = self.color(Semantic::Canvas);
        let mix = |top: f32, bottom: f32| top * raised.a + bottom * (1.0 - raised.a);
        Color::rgba(mix(raised.r, under.r), mix(raised.g, under.g), mix(raised.b, under.b), FLOATING_OPACITY)
    }

    /// Changes the color of a role: a series of a chart in [`Theme::charts`], `highlight` and
    /// `track` in [`Theme::marks`], any other in the palette. Roles that follow from others stay
    /// as they are.
    pub fn set_color(&mut self, role: Semantic, color: Color) {
        if ChartSeries::ROLES.contains(&role) {
            self.charts.set(role, color);
        } else if MarkColors::ROLES.contains(&role) {
            self.marks.set(role, color);
        } else {
            self.palette.set(role, color);
        }
    }

    /// Returns the type style for a named step of the scale.
    pub fn text(&self, style: TextStyle) -> TypeStyle {
        self.typography.get(style)
    }

    /// Padding of a card in this theme's [density](Self::density): `space-6` unless it is compact.
    pub fn card_padding(&self) -> Insets {
        self.card_padding_at(self.density)
    }

    /// Padding of a card in `density`, whatever the theme's own.
    pub fn card_padding_at(&self, density: Density) -> Insets {
        Insets::uniform(match density {
            Density::Comfortable => self.spacing.s6,
            Density::Compact => COMPACT_CARD_PADDING,
        })
    }

    /// Which layout a window `width` logical pixels wide has room for, by
    /// [`Theme::breakpoints`].
    ///
    /// ```
    /// use ravenrs_style::{SizeClass, Theme};
    ///
    /// let theme = Theme::raven_dark();
    /// assert_eq!(theme.size_class(400.0), SizeClass::Compact);
    /// assert!(theme.size_class(1280.0) > SizeClass::Medium);
    /// ```
    pub fn size_class(&self, width: f32) -> SizeClass {
        if width < self.breakpoints.compact {
            SizeClass::Compact
        } else if width < self.breakpoints.medium {
            SizeClass::Medium
        } else {
            SizeClass::Expanded
        }
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::raven_dark()
    }
}

#[cfg(test)]
mod floating_tests {
    use super::{FLOATING_OPACITY, Semantic, Theme};

    #[test]
    fn what_floats_is_nearly_opaque_in_glass_and_the_elevated_surface_elsewhere() {
        let glass = Theme::raven_glass();
        let floating = glass.floating_surface();
        assert!(floating.a >= FLOATING_OPACITY, "{floating:?}");
        // Cards in the page keep the see-through glass.
        assert!(glass.color(Semantic::SurfaceElevated).a < 0.5, "the glass card stays a veil");
        for theme in [Theme::raven_dark(), Theme::raven_light()] {
            assert_eq!(theme.floating_surface(), theme.color(Semantic::SurfaceElevated), "{}", theme.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opaque_over(fg: Color, bg: Color) -> Color {
        bg.lerp(fg.with_alpha(1.0), fg.a)
    }

    /// The design system promises 4.5:1 for text on its grounds in every theme.
    #[test]
    fn text_contrast_meets_wcag_aa() {
        for theme in Theme::builtin() {
            let p = theme.palette;
            let card = opaque_over(p.bg_200, p.bg_000);
            for (name, fg, bg) in [
                ("ink/canvas", p.ink, p.bg_000),
                ("ink/card", p.ink, card),
                ("ink-muted/canvas", p.ink_muted, p.bg_000),
                ("ink-muted/card", p.ink_muted, card),
                ("on-accent/accent", p.on_accent, p.accent),
            ] {
                let ratio = fg.contrast_ratio(bg);
                assert!(ratio >= 4.5, "{}: {name} is {ratio:.2}:1", theme.name);
            }
            assert!(p.focus_ring.contrast_ratio(p.bg_000) >= 3.0, "{}: focus ring", theme.name);
        }
    }

    /// HSL saturation of an opaque color, from 0 to 1.
    fn saturation(c: Color) -> f32 {
        let (max, min) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
        let lightness = (max + min) / 2.0;
        if max == min { 0.0 } else { (max - min) / (1.0 - (2.0 * lightness - 1.0).abs()) }
    }

    /// The darkroom has no tint around the photo, panels lighter than where the photo sits, and
    /// the accent of Raven Dark (#1287).
    #[test]
    fn the_darkroom_is_neutral_with_panels_above_the_photo() {
        let room = Theme::raven_darkroom();
        let p = room.palette;
        for (name, surface) in [
            ("bg-000", p.bg_000),
            ("bg-100", p.bg_100),
            ("bg-200", p.bg_200),
            ("bg-300", p.bg_300),
            ("border", p.border),
            ("control-border", p.control_border),
            ("ink", p.ink),
            ("ink-muted", p.ink_muted),
        ] {
            assert!(saturation(surface) <= 0.02, "{name} is tinted: {:.3}", saturation(surface));
        }
        assert!(p.bg_100.luminance() > p.bg_000.luminance(), "the panel is lighter than the photo's ground");
        assert!(p.bg_200.luminance() > p.bg_100.luminance(), "a card rises above its panel");
        let dark = Theme::raven_dark().palette;
        assert_eq!(
            (p.accent, p.accent_hover, p.accent_pressed, p.focus_ring),
            (dark.accent, dark.accent_hover, dark.accent_pressed, dark.focus_ring)
        );
        for back in [p.bg_000, p.bg_100, p.bg_200] {
            assert!(p.control_border.contrast_ratio(back) >= 3.0, "a field's outline stands out");
        }
        assert_eq!(room.material, Material::Solid);
    }

    /// The colors that paint small text keep 4.5:1 too, on the canvas and on a card.
    #[test]
    fn the_highlight_and_the_soft_accent_read_as_text() {
        for theme in Theme::builtin() {
            let canvas = theme.color(Semantic::Canvas);
            let card = opaque_over(theme.color(Semantic::SurfaceElevated), canvas);
            for role in [Semantic::Highlight, Semantic::AccentSoft] {
                for ground in [canvas, card] {
                    let ratio = theme.color(role).contrast_ratio(ground);
                    assert!(ratio >= 4.5, "{}: {role:?} is {ratio:.2}:1", theme.name);
                }
            }
        }
    }

    #[test]
    fn the_highlight_is_no_other_color_and_the_track_stands_out_from_what_it_lies_on() {
        for theme in Theme::builtin() {
            let highlight = theme.color(Semantic::Highlight);
            for other in [Semantic::Accent, Semantic::AccentSoft, Semantic::Warning, Semantic::Danger] {
                assert_ne!(highlight, theme.color(other), "{}: {other:?}", theme.name);
            }
            let canvas = theme.color(Semantic::Canvas);
            let over = |role: Semantic| opaque_over(theme.color(role), canvas);
            let contrast = |role: Semantic| over(role).contrast_ratio(over(Semantic::SurfaceElevated));
            assert!(contrast(Semantic::Track) > contrast(Semantic::Border), "{}", theme.name);
            assert!(contrast(Semantic::Track) > contrast(Semantic::Control), "{}", theme.name);
        }
    }

    #[test]
    fn an_overline_is_smaller_than_a_caption_and_spaced_out() {
        for theme in Theme::builtin() {
            let (overline, caption) = (theme.text(TextStyle::Overline), theme.text(TextStyle::Caption));
            assert!(overline.size < caption.size, "{}", theme.name);
            assert!(overline.letter_spacing > caption.letter_spacing, "{}", theme.name);
        }
    }

    #[test]
    fn a_window_has_a_size_class_by_its_width() {
        let theme = Theme::raven_dark();
        for (width, class) in [
            (599.0, SizeClass::Compact),
            (600.0, SizeClass::Medium),
            (839.0, SizeClass::Medium),
            (840.0, SizeClass::Expanded),
        ] {
            assert_eq!(theme.size_class(width), class, "{width}");
        }
        let own = Theme { breakpoints: Breakpoints { compact: 400.0, ..BREAKPOINTS }, ..theme };
        assert_eq!(own.size_class(500.0), SizeClass::Medium, "a theme chooses its own widths");
    }

    #[test]
    fn a_compact_theme_pads_its_cards_less_and_the_usual_one_as_always() {
        let theme = Theme::raven_dark();
        assert_eq!(theme.density, Density::Comfortable);
        assert_eq!(theme.card_padding(), Insets::uniform(24.0));
        let compact = Theme { density: Density::Compact, ..theme };
        assert_eq!(compact.card_padding(), Insets::uniform(10.0));
    }

    #[test]
    fn semantic_lookup_matches_palette() {
        let t = Theme::raven_dark();
        assert_eq!(t.color(Semantic::Accent), Color::hex(0x4c66ee));
        assert_eq!(t.text(TextStyle::Metric).size, 42.0);
    }
}
