//! The embedded engine on the GPU: the engine's own compositor ([`ravenrs_effects::gpu::Gpu`], on
//! wgpu: Metal on a Mac, Vulkan or Direct3D 12 elsewhere), attached to the session as its
//! accelerator, as `effectcraft-cli --gpu` does. Without a usable adapter the session renders on
//! the CPU and says why.
//!
//! The compositor is wrapped in [`Counted`], which hands every call to it and counts the frames
//! it rendered itself: a frame the accelerator declines (a feature it does not support, or a
//! light comp the CPU composites faster under the project's Auto renderer) renders on the CPU
//! and is not counted. That count is how a caller, and the tests, know the frames came from the
//! GPU.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use ravenrs_effects::effects::Buf;
use ravenrs_effects::effects::psim::ParticleSim;
use ravenrs_effects::project::ItemId;
use ravenrs_effects::raster::Image;
use ravenrs_effects::raster::inpaint::FillBackend;
use ravenrs_effects::render::three_d::adv::{Prepared, Rendered, Scene, Target};
use ravenrs_effects::render::{Accelerator, AutoPick, FrameMemory, FxStep, Renderer};
use ravenrs_effects::time::Tick;

/// What [`attach`] found: the adapter the frames render on, or why there is none.
#[derive(Clone, Debug, Default)]
pub struct GpuState {
    /// The adapter and its backend ("Apple M2 (Metal)"), when the GPU compositor is attached.
    pub adapter: Option<String>,
    /// Why the session renders on the CPU, when it does.
    pub note: Option<String>,
    frames: Arc<AtomicU64>,
}

impl GpuState {
    /// A session without the GPU, and why.
    pub fn cpu(note: impl Into<String>) -> Self {
        Self { adapter: None, note: Some(note.into()), frames: Arc::default() }
    }

    /// The frames the GPU compositor rendered so far (previews and export frames): those it
    /// declined rendered on the CPU and are not here.
    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }
}

/// Attaches the GPU compositor to `session` when an adapter answers; otherwise leaves it on the
/// CPU with the reason in its `accel_note` (what the engine's System Report and `render.backend`
/// show).
pub fn attach(session: &mut ravenrs_effects::engine::Session) -> GpuState {
    match ravenrs_effects::gpu::Gpu::try_headless() {
        Ok(gpu) => {
            let adapter = gpu.name();
            let frames = Arc::new(AtomicU64::new(0));
            session.accel = Some(Arc::new(Counted { inner: gpu, frames: Arc::clone(&frames) }));
            session.accel_note = None;
            GpuState { adapter: Some(adapter), note: None, frames }
        }
        Err(why) => {
            let note = format!("motor embutido: sem GPU utilizável ({why}); renderiza na CPU");
            session.accel_note = Some(note.clone());
            GpuState::cpu(note)
        }
    }
}

/// An accelerator that hands every call to `inner` and counts the top-level frames it rendered.
/// Every method of [`Accelerator`] is forwarded, the defaulted ones too: a method left out would
/// quietly fall back to the trait's default, which sends that work to the CPU.
struct Counted<A> {
    inner: A,
    frames: Arc<AtomicU64>,
}

impl<A> Counted<A> {
    fn count<T>(&self, frame: Option<T>) -> Option<T> {
        if frame.is_some() {
            self.frames.fetch_add(1, Ordering::Relaxed);
        }
        frame
    }
}

impl<A: Accelerator> Accelerator for Counted<A> {
    fn name(&self) -> String {
        self.inner.name()
    }

    fn comp_frame(&self, r: &Renderer, comp: ItemId, t: Tick) -> Option<Image> {
        self.count(self.inner.comp_frame(r, comp, t))
    }

    fn comp_frame_yuv420(&self, r: &Renderer, comp: ItemId, t: Tick, bg: [f32; 3]) -> Option<Vec<u8>> {
        self.count(self.inner.comp_frame_yuv420(r, comp, t, bg))
    }

    fn supports_effect(&self, id: &str) -> bool {
        self.inner.supports_effect(id)
    }

    fn effects(&self, chain: &[FxStep], buf: &Buf, levels: Option<f32>) -> Option<Buf> {
        self.inner.effects(chain, buf, levels)
    }

    fn raster_3d(&self, scene: &Scene) -> Option<Target> {
        self.inner.raster_3d(scene)
    }

    fn render_3d(&self, run: &Prepared) -> Option<Rendered> {
        self.inner.render_3d(run)
    }

    fn particles(&self) -> Option<&dyn ParticleSim> {
        self.inner.particles()
    }

    fn inpaint(&self) -> Option<&dyn FillBackend> {
        self.inner.inpaint()
    }

    fn auto_pick(&self) -> Option<&AutoPick> {
        self.inner.auto_pick()
    }

    fn frame_memory(&self) -> Option<FrameMemory> {
        self.inner.frame_memory()
    }

    fn available(&self) -> bool {
        self.inner.available()
    }

    fn frame_begin(&self) {
        self.inner.frame_begin();
    }

    fn pass_begin(&self) {
        self.inner.pass_begin();
    }

    fn frame_end(&self) {
        self.inner.frame_end();
    }

    fn render_end(&self) {
        self.inner.render_end();
    }

    fn pass_missed(&self) -> bool {
        self.inner.pass_missed()
    }

    fn miss_gate(&self) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        self.inner.miss_gate()
    }

    fn settle(&self) -> Option<std::pin::Pin<Box<dyn std::future::Future<Output = ()> + '_>>> {
        self.inner.settle()
    }
}
