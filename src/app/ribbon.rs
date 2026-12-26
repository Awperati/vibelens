//! The moving ribbon behind the first pages, drawn by the graphics card.

use super::theme;
use eframe::egui::{Rect, Ui};
use eframe::egui_wgpu::{self, CallbackResources, RenderState, ScreenDescriptor, wgpu};
use eframe::epaint::PaintCallbackInfo;

struct Drawer {
    pipeline: wgpu::RenderPipeline,
    look: wgpu::Buffer,
    group: wgpu::BindGroup,
    linear: bool,
}

struct Frame([f32; 12]);

/// Gets the graphics card ready. Without this the pages have a plain background.
pub fn install(state: &RenderState) {
    let device = &state.device;
    let shader = device.create_shader_module(wgpu::include_wgsl!("ribbon.wgsl"));
    let look = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("ribbon"),
        size: std::mem::size_of::<Frame>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ribbon"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fragment"),
            compilation_options: Default::default(),
            targets: &[Some(state.target_format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ribbon"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: look.as_entire_binding() }],
    });
    let linear = state.target_format.is_srgb();
    state.renderer.write().callback_resources.insert(Drawer { pipeline, look, group, linear });
}

impl egui_wgpu::CallbackTrait for Frame {
    fn prepare(
        &self,
        _: &wgpu::Device,
        queue: &wgpu::Queue,
        _: &ScreenDescriptor,
        _: &mut wgpu::CommandEncoder,
        resources: &mut CallbackResources,
    ) -> Vec<wgpu::CommandBuffer> {
        if let Some(d) = resources.get::<Drawer>() {
            let mut look = self.0;
            look[5] = f32::from(d.linear);
            let bytes: Vec<u8> = look.iter().flat_map(|x| x.to_ne_bytes()).collect();
            queue.write_buffer(&d.look, 0, &bytes);
        }
        vec![]
    }

    fn paint(&self, _: PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, resources: &CallbackResources) {
        if let Some(d) = resources.get::<Drawer>() {
            pass.set_pipeline(&d.pipeline);
            pass.set_bind_group(0, &d.group, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// `strong` is how visible the ribbon is. `rich` adds a slow swirl behind it.
pub fn paint(ui: &Ui, area: Rect, strong: f32, rich: bool) {
    let back = theme::colors(ui).back;
    let [r, g, b] = [back.r(), back.g(), back.b()].map(|x| f32::from(x) / 255.0);
    // Starts in the middle of the movement. Seconds stay small enough to be exact.
    let time = (40.0 + ui.input(|i| i.time) % 36_000.0) as f32;
    let swirl = if rich { 0.55 } else { 0.0 };
    let wide = area.width() / area.height().max(1.0);
    let dark = f32::from(ui.visuals().dark_mode);
    let text = 370.0 / area.width().max(1.0);
    let look = [wide, time, strong, swirl, dark, 0.0, 0.78, text, r, g, b, 1.0];
    ui.painter().add(egui_wgpu::Callback::new_paint_callback(area, Frame(look)));
}
