//! A fully wired [`Session`]: footage decoding through `effectcraft-media` (FilmCraft's codecs),
//! the media importer, the expression engine, JavaScript scripting (`effectcraft-script`) and
//! Render Queue export through `effectcraft-export` (craft-libs' encoders). Frontends (desktop,
//! CLI, MCP, web) start here.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::sync::Arc;

use crate::engine::project::render_queue::OutputFormat;
use crate::engine::{ExportJob, ExportResult, Exporter, Importer, Session};
use crate::project::Footage;
pub use crate::script;

pub mod app_dirs;

struct MediaImporter;

impl Importer for MediaImporter {
    fn probe(&self, path: &str) -> Result<Footage, String> {
        crate::media::probe(path).map_err(|e| e.to_string())
    }
    fn probe_noting(&self, path: &str) -> Result<(Footage, Option<String>), String> {
        crate::media::probe_noting(path).map_err(|e| e.to_string())
    }
}

/// Render Queue export via `effectcraft-export`: to the file system, or to `sink` (the web app
/// turns written files into downloads).
#[derive(Default)]
pub struct FileExporter {
    pub sink: Option<Arc<crate::export::Sink>>,
}

impl Exporter for FileExporter {
    fn formats(&self) -> Vec<OutputFormat> {
        crate::export::available_formats()
    }
    fn supports_skip_existing(&self, settings: &crate::project::render_queue::RenderSettings) -> bool {
        // The exporter's existence check precedes storage-overflow redirection.
        self.sink.is_none() && !cfg!(target_arch = "wasm32") && !settings.storage_overflow
    }
    fn export(&self, job: &ExportJob, progress: &mut dyn FnMut(u64, u64) -> bool) -> Result<ExportResult, String> {
        crate::engine::render::passes::block_on(self.export_async(job, progress))
    }

    fn export_async<'a>(
        &'a self,
        job: &'a ExportJob<'a>,
        progress: &'a mut dyn FnMut(u64, u64) -> bool,
    ) -> crate::engine::render_queue::LocalFuture<'a, Result<ExportResult, String>> {
        Box::pin(async move {
            let j = crate::export::Job {
                project: job.project,
                footage: job.footage,
                expr: job.expr,
                accel: job.accel,
                comp: job.item.comp,
                settings: &job.item.settings,
                output: &job.item.output,
                path: job.path,
                sink: self.sink.as_deref(),
                options: crate::export::JobOptions {
                    log: job.item.log,
                    label: job.label.clone(),
                    storage: job.storage,
                    overflow: job.project.render_prefs.overflow_folders.clone(),
                    caches: job.caches.map(|c| crate::export::JobCaches { gpu: &c.gpu, cpu: &c.cpu }),
                    renderer: job.renderer,
                    gpu_frames: job.gpu_frames,
                    free_memory: Some(&free_memory),
                    cache_budget: job.cache_budget,
                },
                nested_switches: job.nested_switches,
            };
            match crate::export::export_async(&j, &mut |p| progress(p.done, p.total)).await {
                Ok(r) => Ok(ExportResult {
                    path: r.path,
                    frames: r.frames,
                    width: r.width,
                    height: r.height,
                    bytes: r.bytes,
                    seconds: r.seconds,
                    audio: r.audio,
                    log: r.log,
                    overflow: r.overflow,
                    timing: Some(r.timing),
                }),
                Err(crate::export::ExportError::Cancelled) => Err(crate::engine::render_queue::CANCELLED.into()),
                Err(e) => Err(e.to_string()),
            }
        })
    }
}

/// The memory the system can hand out now, for an export's Auto CPU frames in flight (#1615).
fn free_memory() -> Option<u64> {
    crate::engine::sysinfo::memory().map(|m| m.available)
}

/// A new session with media, import, expressions, scripting and export enabled.
pub fn session() -> Session {
    let mut s = Session {
        // The desktop app, the CLI and the MCP server share installed Roto Brush models.
        models_dir: config_dir().map(|d| d.join("models")),
        exporter: Some(Arc::new(FileExporter::default())),
        footage: Arc::new(crate::media::MediaPool::new()),
        importer: Some(Arc::new(MediaImporter)),
        expr: Some(Arc::new(crate::expr::Expressions)),
        expr_check: Some(crate::expr::check_syntax),
        plugin_loader: crate::plugin::wasm_available().then_some(crate::plugin::loader as crate::engine::PluginLoader),
        helpers: helper_hooks(),
        plugin_previewer: crate::plugin::wasm_available().then_some(crate::plugin::preview as crate::engine::PluginPreviewer),
        plugins_dir: config_dir().map(|d| d.join("Plug-ins")),
        ..Default::default()
    };
    crate::script::install(&mut s);
    // The caches' common budget from the start (#3298): the CLI and the MCP server never load
    // the settings, and the caches have no limits of their own below it. Without a memory
    // reading yet, the budget for unknown RAM ([`headless_session`] takes one).
    s.apply_cache_budgets();
    // A session without a memory reading: a request for a file's planes over the fixed limit
    // asks for it once (#3749).
    crate::engine::render::memory::set_decode_limit_source(Some(installed_memory_budget));
    s
}

/// [`session`] for a frontend without a window (the CLI, its MCP server, scripts and replays):
/// reads the system's memory once (#3941), so the caches share the budget of the installed RAM
/// as in the desktop app instead of the budget for unknown RAM. The desktop app reads it in the
/// background every few seconds instead (`Session::memory_tick`); this waits for the reading
/// (about a second on Windows). A session that can't read it keeps the budget for unknown RAM.
/// Its footage frames keep at most [`crate::engine::prefs::HEADLESS_MEDIA_CACHE`] (#4157): a
/// render reads each frame about once, and frames kept up to the whole budget ran a render under
/// a container's memory limit out of memory.
pub fn headless_session() -> Session {
    let mut s = session();
    s.footage_cap = Some(usize::try_from(crate::engine::prefs::HEADLESS_MEDIA_CACHE).unwrap_or(usize::MAX));
    s.apply_cache_budgets();
    s.take_memory_reading(crate::engine::sysinfo::memory());
    s
}

/// The memory budget of the installed RAM with the default settings: what one file's decoded
/// planes may take when a request is over the fixed limit and the session read no memory.
fn installed_memory_budget() -> Option<usize> {
    let memory = crate::engine::sysinfo::memory()?;
    Some(crate::engine::prefs::Prefs::default().memory_budget(Some(memory), false).bytes)
}

/// External effect helpers run as child processes: native builds only.
#[cfg(not(target_arch = "wasm32"))]
fn helper_hooks() -> Option<crate::engine::HelperHooks> {
    use crate::helper_host as hh;
    // Effects that keep stopping their helper are remembered in the settings folder.
    if let Some(dir) = config_dir() {
        hh::blocklist::set_state_dir(dir);
    }
    fn scan(retry: bool) -> serde_json::Value {
        hh::scan_paths(&hh::default_search_paths(config_dir().as_deref()), retry)
    }
    Some(crate::engine::HelperHooks { scan, load: hh::load_path, list: hh::list })
}

#[cfg(target_arch = "wasm32")]
fn helper_hooks() -> Option<crate::engine::HelperHooks> {
    None
}

/// Stop the external effect helpers (when the app quits).
pub fn stop_helpers() {
    #[cfg(not(target_arch = "wasm32"))]
    crate::helper_host::stop_all();
}

/// The platform config directory for EffectCraft (`EFFECTCRAFT_CONFIG_DIR` overrides):
/// `~/Library/Application Support/EffectCraft` (macOS), `%APPDATA%\EffectCraft` (Windows),
/// `$XDG_CONFIG_HOME/effectcraft` or `~/.config/effectcraft` (Linux and others). A `portable.txt`
/// beside the executable puts it in `EffectCraftData` there instead ([`app_dirs`]). A Nightly launch
/// uses the private profile root its launcher selected (`app_dirs::set_profile_root`).
pub fn config_dir() -> Option<std::path::PathBuf> {
    app_dirs::current().dir.clone()
}

#[cfg(test)]
mod tests;
