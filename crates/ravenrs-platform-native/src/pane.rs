//! One window of the app: its interface, its surface and its screen reader adapter.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use ravenrs_core::{AccessTree, CursorIcon, Event, FrameSample, Modifiers, Point, PointerButton, Rect, Size};
use ravenrs_render::{GpuContext, GpuError, Renderer, preferred_surface_format, surface_report, wgpu};
use ravenrs_widgets::{Diagnostics, Ui, WindowKey};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseScrollDelta, WindowEvent};
use winit::event_loop::OwnedDisplayHandle;
use winit::window::{Window, WindowId};

use crate::input::map_button;
use crate::{PlatformError, access, diagnostics, files};

/// Wheel pixels that ask for twice the size, with Ctrl held.
const WHEEL_PER_ZOOM: f32 = 400.0;

pub(crate) struct WindowState {
    // Field order matters: the surface must drop before the window.
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    instance: wgpu::Instance,
    pub(crate) gpu: GpuContext,
    renderer: Renderer,
    /// Shared by the windows that draw with the same device.
    device_lost: Arc<AtomicBool>,
    cursor: CursorIcon,
    pub(crate) window: Arc<Window>,
}

/// The AccessKit adapter of a window and what it last sent.
pub(crate) struct Access {
    pub(crate) adapter: accesskit_winit::Adapter,
    /// A screen reader asked for the tree; updates are sent while true.
    pub(crate) active: bool,
    pub(crate) last: Option<AccessTree>,
}

/// One window of the app and everything that is its own.
pub(crate) struct Pane {
    pub(crate) key: WindowKey,
    pub(crate) ui: Ui,
    pub(crate) window: Option<WindowState>,
    pub(crate) access: Option<Access>,
    /// Last pointer position in logical pixels.
    pub(crate) pointer: Option<Point>,
    /// Time and place of the last primary release, to detect double clicks.
    last_click: Option<(std::time::Instant, Point)>,
    /// The diagnostics panel is open, so the frames are being looked at closely.
    looking: bool,
}

impl Pane {
    pub(crate) fn new(key: WindowKey, ui: Ui) -> Self {
        Self { key, ui, window: None, access: None, pointer: None, last_click: None, looking: false }
    }

    /// Whether this is the window winit calls `id`.
    pub(crate) fn is(&self, id: WindowId) -> bool {
        self.window.as_ref().is_some_and(|state| state.window.id() == id)
    }

    pub(crate) fn request_redraw(&self) {
        if let Some(state) = &self.window {
            state.window.request_redraw();
        }
    }

    /// The GPU went away, and the next frame prepares it again.
    pub(crate) fn lost_gpu(&self) -> bool {
        self.window.as_ref().is_some_and(|state| state.device_lost.load(Ordering::SeqCst))
    }

    /// Where the content of the window is on the desktop: its corner and size, and how many
    /// desktop units a logical pixel takes. `None` where the system does not tell.
    pub(crate) fn place(&self) -> Option<(Rect, f32)> {
        let window = &self.window.as_ref()?.window;
        if window.is_minimized() == Some(true) {
            return None;
        }
        let origin = window.inner_position().ok()?;
        let scale = window.scale_factor();
        let size = window.inner_size().to_logical::<f32>(scale);
        // A point of macOS's desktop is the same length on every screen; elsewhere the desktop
        // is in pixels.
        let (origin, unit) = if cfg!(target_os = "macos") {
            let origin = origin.to_logical::<f32>(scale);
            (Point::new(origin.x, origin.y), 1.0)
        } else {
            (Point::new(origin.x as f32, origin.y as f32), scale as f32)
        };
        Some((Rect { origin, size: Size::new(size.width, size.height) }, unit))
    }

    /// Tells the views of every window where this one is now.
    pub(crate) fn tell_place(&self) {
        if let Some((rect, unit)) = self.place() {
            self.ui.windows().set_place(self.key, rect.origin, rect.size, unit);
        }
    }

    /// Prepares the GPU for `window`. With `shared`, another window of the app whose device this
    /// one draws with too, which is what makes it open at once.
    pub(crate) fn init_gpu(
        &mut self,
        display: &OwnedDisplayHandle,
        window: Arc<Window>,
        shared: Option<&WindowState>,
        diagnostics: Option<&Diagnostics>,
    ) -> Result<WindowState, PlatformError> {
        let surface_of = |instance: &wgpu::Instance| {
            instance.create_surface(window.clone()).map_err(|e| GpuError::Surface(e.to_string()))
        };
        let mut taken = None;
        if let Some(other) = shared.filter(|other| !other.device_lost.load(Ordering::SeqCst)) {
            let surface = surface_of(&other.instance)?;
            // Two screens can belong to two GPUs.
            if other.gpu.adapter.is_surface_supported(&surface) {
                taken = Some((
                    other.instance.clone(),
                    surface,
                    other.gpu.clone(),
                    other.device_lost.clone(),
                    false,
                ));
            }
        }
        let (instance, surface, gpu, device_lost, own_device) = match taken {
            Some(taken) => taken,
            None => {
                let instance = diagnostics::new_instance(Some(display), false);
                let surface = surface_of(&instance)?;
                let gpu = pollster::block_on(GpuContext::new(&instance, Some(&surface)))?;
                (instance, surface, gpu, Arc::new(AtomicBool::new(false)), true)
            }
        };
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = preferred_surface_format(&caps.formats)
            .ok_or_else(|| GpuError::Surface("the surface reports no supported formats".into()))?;
        let size = window.inner_size();
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::AutoVsync,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&gpu.device, &config);
        if let Some(diagnostics) = diagnostics {
            let described = surface_report(&caps, format, config.present_mode);
            let (display, adapter) = (display.clone(), gpu.adapter.clone());
            diagnostics.set_report_source(move || {
                diagnostics::gather(Some(&display), &adapter, Some(described.clone()))
            });
        }
        if own_device {
            let (lost, lost_window) = (device_lost.clone(), window.clone());
            gpu.device.set_device_lost_callback(move |reason, message| {
                tracing::error!(?reason, message, "GPU device lost; recreating it");
                lost.store(true, Ordering::SeqCst);
                lost_window.request_redraw();
            });
        }
        let mut renderer = Renderer::new(&gpu.device, &gpu.queue, format);
        // Cables swing on the GPU: one compute dispatch a frame for all of them.
        if let Some(cables) = ravenrs_render::GpuCables::new(&gpu.device, &gpu.queue) {
            renderer.set_cables(Some(cables.drawer()));
            self.ui.set_cable_world(Box::new(cables));
        }

        let redraw = window.clone();
        self.ui.set_waker(move || redraw.request_redraw());
        self.update_viewport(&window, size);
        window.request_redraw();
        tracing::info!(?format, width = size.width, height = size.height, "window ready");
        Ok(WindowState {
            surface,
            config,
            instance,
            gpu,
            renderer,
            device_lost,
            cursor: CursorIcon::Default,
            window,
        })
    }

    fn update_viewport(&mut self, window: &Window, size: PhysicalSize<u32>) {
        let scale = window.scale_factor() as f32;
        let logical = Size::new(size.width as f32 / scale, size.height as f32 / scale);
        self.ui.set_viewport(logical, scale);
    }

    pub(crate) fn resized(&mut self, size: PhysicalSize<u32>) {
        let Some(state) = &mut self.window else { return };
        state.config.width = size.width.max(1);
        state.config.height = size.height.max(1);
        state.surface.configure(&state.gpu.device, &state.config);
        let window = state.window.clone();
        self.update_viewport(&window, size);
        window.request_redraw();
    }

    /// Hands an event to the interface, as of `clock`.
    pub(crate) fn dispatch(&mut self, event: Event, clock: f64) {
        self.ui.set_time(clock);
        let redraw = self.ui.handle_event(&event);
        if let Some(state) = &mut self.window {
            let cursor = self.ui.cursor();
            if cursor != state.cursor {
                state.window.set_cursor(match cursor {
                    CursorIcon::Default => winit::window::CursorIcon::Default,
                    CursorIcon::Pointer => winit::window::CursorIcon::Pointer,
                    CursorIcon::Text => winit::window::CursorIcon::Text,
                    CursorIcon::ColResize => winit::window::CursorIcon::ColResize,
                    CursorIcon::RowResize => winit::window::CursorIcon::RowResize,
                    CursorIcon::NwseResize => winit::window::CursorIcon::NwseResize,
                    CursorIcon::NeswResize => winit::window::CursorIcon::NeswResize,
                    CursorIcon::Grabbing => winit::window::CursorIcon::Grabbing,
                    CursorIcon::NotAllowed => winit::window::CursorIcon::NotAllowed,
                    CursorIcon::Move => winit::window::CursorIcon::Move,
                    _ => winit::window::CursorIcon::Default,
                });
                state.cursor = cursor;
            }
            if redraw {
                state.window.request_redraw();
            }
        }
    }

    /// What winit tells about this window alone: its size, the pointer and the files over it.
    pub(crate) fn handle(&mut self, event: WindowEvent, modifiers: &Modifiers, clock: f64) {
        match event {
            WindowEvent::Resized(size) => self.resized(size),
            WindowEvent::ScaleFactorChanged { .. } => {
                if let Some(state) = &self.window {
                    let window = state.window.clone();
                    self.update_viewport(&window, window.inner_size());
                    window.request_redraw();
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let scale = self.ui.scale().max(f32::EPSILON) as f64;
                let PhysicalPosition { x, y } = position;
                let p = Point::new((x / scale) as f32, (y / scale) as f32);
                self.pointer = Some(p);
                // A drag can leave the window, and is followed on the desktop then.
                self.tell_place();
                self.dispatch(Event::PointerMove { position: p }, clock);
            }
            WindowEvent::HoveredFile(_) => self.ui.set_files_over(true),
            WindowEvent::HoveredFileCancelled => self.ui.set_files_over(false),
            WindowEvent::DroppedFile(path) => {
                // Nothing here knows how large a place will take; this keeps a drop
                // from filling the memory with something no place would keep.
                if let Some(file) = files::read_picked(&path, Some(files::MOST_DROPPED_BYTES)) {
                    self.ui.drop_files(self.pointer, vec![file]);
                }
            }
            // The button that is down keeps the pointer with this window.
            WindowEvent::CursorLeft { .. } if self.ui.is_dragging() => {}
            WindowEvent::CursorLeft { .. } => {
                self.pointer = None;
                self.dispatch(Event::PointerLeave, clock);
            }
            WindowEvent::MouseInput { state, button, .. } => {
                if let Some(position) = self.pointer {
                    self.tell_place();
                    let button = map_button(button);
                    let event = match state {
                        ElementState::Pressed => Event::PointerDown { position, button },
                        ElementState::Released => Event::PointerUp { position, button },
                    };
                    self.dispatch(event, clock);
                    if state == ElementState::Released && button == PointerButton::Primary {
                        let now = std::time::Instant::now();
                        let double = self.last_click.is_some_and(|(t, p)| {
                            now.duration_since(t).as_millis() < 450
                                && (p.x - position.x).hypot(p.y - position.y) < 5.0
                        });
                        if double {
                            self.last_click = None;
                            self.dispatch(Event::DoubleClick { position }, clock);
                        } else {
                            self.last_click = Some((now, position));
                        }
                    }
                }
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if let Some(position) = self.pointer {
                    let delta = match delta {
                        // One notch scrolls three 16px lines, as browsers do.
                        MouseScrollDelta::LineDelta(x, y) => Point::new(x * 48.0, y * 48.0),
                        MouseScrollDelta::PixelDelta(p) => {
                            let scale = self.ui.scale().max(f32::EPSILON) as f64;
                            Point::new((p.x / scale) as f32, (p.y / scale) as f32)
                        }
                    };
                    // Shift turns a wheel that only goes up and down sideways, as browsers do.
                    let delta =
                        if modifiers.shift && delta.x == 0.0 { Point::new(delta.y, 0.0) } else { delta };
                    let event = if modifiers.ctrl {
                        // How touchpads on Windows send a pinch, and how a mouse asks to zoom.
                        Event::Pinch { position, delta: delta.y / WHEEL_PER_ZOOM }
                    } else {
                        Event::Scroll { position, delta }
                    };
                    self.dispatch(event, clock);
                }
            }
            WindowEvent::PinchGesture { delta, .. } => {
                if let Some(position) = self.pointer {
                    self.dispatch(Event::Pinch { position, delta: delta as f32 }, clock);
                }
            }
            _ => {}
        }
    }

    /// Builds and draws a frame. `diagnostics` is the panel that looks at this window's frames,
    /// and `shared` as in [`Pane::init_gpu`], for when the GPU has to be prepared again.
    pub(crate) fn redraw(
        &mut self,
        clock: f64,
        started: std::time::Instant,
        display: &OwnedDisplayHandle,
        shared: Option<&WindowState>,
        diagnostics: Option<&Diagnostics>,
    ) {
        if self.lost_gpu()
            && let Some(old) = self.window.take()
        {
            let window = old.window.clone();
            drop(old);
            match self.init_gpu(display, window, shared, diagnostics) {
                Ok(state) => self.window = Some(state),
                Err(e) => tracing::error!(error = %e, "GPU recovery failed"),
            }
        }
        self.ui.set_time(clock);
        let Some(state) = &mut self.window else { return };
        let scale = self.ui.scale();
        // Looking costs a little, so it only happens while the panel is open.
        let looking = diagnostics.is_some_and(Diagnostics::is_open);
        if looking != self.looking {
            self.looking = looking;
            let clock: Option<Rc<dyn Fn() -> f64>> =
                looking.then(|| Rc::new(move || started.elapsed().as_secs_f64()) as Rc<dyn Fn() -> f64>);
            self.ui.set_phase_clock(clock);
            self.ui.set_view_profiling(looking);
            state.renderer.set_gpu_timing(looking);
        }
        let started = std::time::Instant::now();
        let scene = self.ui.update();
        let updated = started.elapsed();
        let frame = match state.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) => frame,
            wgpu::CurrentSurfaceTexture::Suboptimal(frame) => {
                state.surface.configure(&state.gpu.device, &state.config);
                frame
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                state.surface.configure(&state.gpu.device, &state.config);
                state.window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return,
            other => {
                tracing::error!(?other, "could not acquire a frame");
                return;
            }
        };
        let acquired = started.elapsed();
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let stats = state.renderer.render(scene, &view, (state.config.width, state.config.height), scale);
        let rendered = started.elapsed();
        state.window.pre_present_notify();
        state.gpu.queue.present(frame);
        tracing::debug!(
            update = ?updated,
            acquire = ?acquired - updated,
            render = ?rendered - acquired,
            present = ?started.elapsed() - rendered,
            ?stats,
            "frame rendered"
        );
        let total = started.elapsed();
        if let Some(diagnostics) = diagnostics {
            if looking {
                diagnostics.set_view_costs(self.ui.view_costs());
            }
            diagnostics.record(FrameSample {
                work: self.ui.take_frame_work(),
                render_work: stats.work(),
                update: updated,
                acquire: acquired - updated,
                render: rendered - acquired,
                present: total - rendered,
                quads: stats.quads,
                glyphs: stats.glyphs,
                draw_calls: stats.draw_calls,
                size: (state.config.width, state.config.height),
                scale,
            });
        }
        if self.ui.needs_redraw() {
            state.window.request_redraw();
        }
        self.update_access();
    }

    /// Sends the accessibility tree to the screen reader if one is listening
    /// and the tree changed.
    pub(crate) fn update_access(&mut self) {
        let Some(access) = &mut self.access else { return };
        if !access.active {
            return;
        }
        let tree = self.ui.access_tree();
        if access.last.as_ref() == Some(&tree) {
            return;
        }
        let scale = f64::from(self.ui.scale());
        access.adapter.update_if_active(|| access::tree_update(&tree, scale));
        access.last = Some(tree);
    }

    /// The screen reader asked for something of this window.
    pub(crate) fn hear_access(&mut self, event: accesskit_winit::WindowEvent, clock: f64) {
        use accesskit_winit::WindowEvent as A;
        match event {
            A::InitialTreeRequested => {
                if let Some(access) = &mut self.access {
                    access.active = true;
                    access.last = None;
                }
                self.ui.update();
                self.update_access();
            }
            A::ActionRequested(request) => {
                let Some(action) = access::action(request.action) else { return };
                self.ui.set_time(clock);
                let text = match &request.data {
                    Some(accesskit::ActionData::Value(text)) => Some(text.to_string()),
                    _ => None,
                };
                let redraw = match (action, text) {
                    (ravenrs_core::AccessAction::SetValue, Some(text)) => {
                        self.ui.set_access_value(request.target_node.0, &text)
                    }
                    (action, _) => self.ui.perform_action(request.target_node.0, action),
                };
                if redraw {
                    self.request_redraw();
                }
            }
            A::AccessibilityDeactivated => {
                if let Some(access) = &mut self.access {
                    access.active = false;
                    access.last = None;
                }
            }
        }
    }
}
