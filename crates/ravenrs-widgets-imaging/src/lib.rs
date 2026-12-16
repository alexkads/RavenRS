//! RavenRS instruments for pictures, fed by the caller's data: `Histogram`, `Ruler`, `ColorWheel`,
//! `CurveEditor`, `ZoomPanView`, `Minimap`, `CropOverlay`, `Eyedropper`, `CompareView`, `ImageLightbox`
//! and more, and `Lottie` (feature `lottie`).
//!
//! Applications depend on `ravenrs-widgets` (or `ravenrs`), which re-exports all of this by the
//! same names.

// The base and the kit, by the names the components use: `crate::Button`, `crate::Tabs`,
// `crate::context::BuildCx`.
/// The stories of the components of this crate (feature `book`).
#[cfg(feature = "book")]
pub mod book;

#[allow(unused_imports)]
use ravenrs_widgets_base::*;
#[allow(unused_imports)]
use ravenrs_widgets_kit::*;

#[doc(hidden)]
pub mod imaging;
#[cfg(feature = "lottie")]
#[doc(hidden)]
pub mod lottie;
#[cfg(feature = "testing")]
pub mod testing;

pub use imaging::{
    BoxHandle, BoxTransform, BrushOverlay, ColorWheel, CompareMode, CompareSide, CompareView,
    CompositionGuide, ContentSpace, CropArea, CropOverlay, CurveEditor, Eyedropper, EyedropperArea,
    EyedropperState, FrameSource, Gradient, GradientHandles, GradientKind, GuideAxis, GuideLine, GuideLines,
    Histogram, HistogramChannel, HistogramScale, HueSaturation, ImageLightbox, LightboxItem, LiquifyBrush,
    LiquifyStroke, LiquifyTool, Marquee, Minimap, ParametricCurve, PathEditor, PenPath, PenPoint, PenSegment,
    Protractor, RubberBand, RuleOfThirdsGrid, Ruler, RulerGuide, RulerGuides, ToneRegion, ToneRegions,
    TransformHandles, VideoPreview, WarpHandles, WarpMesh, ZoomPanPaint, ZoomPanView,
};
#[cfg(feature = "lottie")]
pub use lottie::Lottie;
