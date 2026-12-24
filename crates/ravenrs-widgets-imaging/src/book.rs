//! The stories of the components of this crate, for RavenComponentBook: see
//! `ravenrs_widgets_base::book`.

#[allow(unused_imports)]
use ravenrs_widgets_base::book::{ComponentBook, Meta};

/// The stories of the components of this crate that give them, in the order the book lists
/// them.
pub fn stories() -> Vec<Meta> {
    generated()
}

// rcb-scaffold: begin
mod brush_overlay;
mod color_wheel;
mod compare_view;
mod crop_overlay;
mod curve_editor;
mod eyedropper;
mod gradient_handles;
mod guide_lines;
mod histogram;
mod image_lightbox;
mod liquify_brush;
#[cfg(feature = "lottie")]
mod lottie;
mod marquee;
mod minimap;
mod parametric_curve;
mod path_editor;
mod protractor;
mod rubber_band;
mod rule_of_thirds_grid;
mod ruler;
mod ruler_guides;
mod transform_handles;
mod video_preview;
mod warp_handles;
mod zoom_pan_view;
#[allow(unused_imports)]
use ravenrs_widgets_base::AnyView;

/// The stories written by scripts/rcb-scaffold.py, in name order.
#[allow(
    unused_mut,
    clippy::vec_init_then_push,
    reason = "an entry may sit behind a feature, as its component does"
)]
pub(crate) fn generated() -> Vec<Meta> {
    let mut all = Vec::new();
    all.push(<crate::ColorWheel as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::CompareView as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::CropOverlay as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::CurveEditor as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::Eyedropper as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::Histogram as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::ImageLightbox as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::LiquifyBrush as ravenrs_widgets_base::book::ComponentBook>::book());
    #[cfg(feature = "lottie")]
    all.push(<crate::Lottie as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::Marquee as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::Minimap as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::PathEditor as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::Protractor as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::ParametricCurve as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::GuideLines as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::GradientHandles as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::BrushOverlay as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::RubberBand as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::RuleOfThirdsGrid as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::Ruler as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::RulerGuides as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::TransformHandles as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::VideoPreview as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::ZoomPanView as ravenrs_widgets_base::book::ComponentBook>::book());
    all.push(<crate::WarpHandles as ravenrs_widgets_base::book::ComponentBook>::book());
    all
}
// rcb-scaffold: end
