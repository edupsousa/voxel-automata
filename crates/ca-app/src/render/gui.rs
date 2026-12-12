//! egui integration: winit input, per-frame UI run, and the wgpu overlay pass.

use super::Overlay;
use super::context::GpuContext;
use winit::event::WindowEvent;
use winit::window::Window;

pub struct Gui {
    ctx: egui::Context,
    state: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    /// Texture changes not yet uploaded. Kept across skipped frames so none are lost.
    pending_textures: egui::TexturesDelta,
}

/// Tessellated output of one UI pass, ready to paint.
pub struct GuiFrame {
    jobs: Vec<egui::ClippedPrimitive>,
    pub pixels_per_point: f32,
}

impl Gui {
    pub fn new(window: &Window, gpu: &GpuContext) -> Self {
        let ctx = egui::Context::default();
        // Some compositors (WSLg) report scale 1 on HiDPI screens; let the
        // user scale the UI by hand.
        if let Some(zoom) = std::env::var("CA_UI_SCALE")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
            .filter(|z| (0.5..=4.0).contains(z))
        {
            ctx.set_zoom_factor(zoom);
        }
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        let renderer = egui_wgpu::Renderer::new(
            &gpu.device,
            gpu.config.format,
            egui_wgpu::RendererOptions::default(),
        );
        Self {
            ctx,
            state,
            renderer,
            pending_textures: egui::TexturesDelta::default(),
        }
    }

    /// Feeds a window event to egui. Returns `true` if egui consumed it.
    pub fn on_event(&mut self, window: &Window, event: &WindowEvent) -> bool {
        self.state.on_window_event(window, event).consumed
    }

    /// Effective egui points-to-pixels ratio (window scale times zoom).
    pub fn pixels_per_point(&self) -> f32 {
        self.ctx.pixels_per_point()
    }

    pub fn wants_keyboard(&self) -> bool {
        self.ctx.egui_wants_keyboard_input()
    }

    pub fn run(&mut self, window: &Window, mut ui_fn: impl FnMut(&mut egui::Ui)) -> GuiFrame {
        let input = self.state.take_egui_input(window);
        let out = self.ctx.run_ui(input, |ui| ui_fn(ui));
        self.state
            .handle_platform_output(window, out.platform_output);
        self.pending_textures.append(out.textures_delta);
        GuiFrame {
            jobs: self.ctx.tessellate(out.shapes, out.pixels_per_point),
            pixels_per_point: out.pixels_per_point,
        }
    }

    /// Paints `frame` over the whole target, after the 3D scene.
    pub fn paint(&mut self, o: &mut Overlay<'_>, frame: &GuiFrame) {
        let screen = egui_wgpu::ScreenDescriptor {
            size_in_pixels: o.size_px,
            pixels_per_point: frame.pixels_per_point,
        };
        for (id, deltas) in &self.pending_textures.set {
            for delta in deltas {
                self.renderer.update_texture(o.device, o.queue, *id, delta);
            }
        }
        let extra =
            self.renderer
                .update_buffers(o.device, o.queue, o.encoder, &frame.jobs, &screen);
        o.extra_buffers.extend(extra);
        {
            let mut pass = o
                .encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("egui pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: o.target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            self.renderer.render(&mut pass, &frame.jobs, &screen);
        }
        for id in &self.pending_textures.free {
            self.renderer.free_texture(id);
        }
        // Applied: clear so nothing is re-sent and the delta's drop check stays quiet.
        self.pending_textures.clear();
    }
}
