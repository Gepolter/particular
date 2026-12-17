use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use calloop::timer::{Timer, TimeoutAction};
mod control;
use control::State;
use smithay_client_toolkit::reexports::calloop_wayland_source::WaylandSource;
use tracing::{info, error};
use std::ptr::NonNull;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use raw_window_handle::{
    RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle, WaylandWindowHandle,
};
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState},
    delegate_compositor, delegate_layer, delegate_output, delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shell::{
        wlr_layer::{
            Anchor, Layer, LayerShell, LayerShellHandler, LayerSurface, LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_output, wl_surface},
    Connection, Proxy, QueueHandle,
};

// --- Types ---

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct Particle {
    pos: [f32; 2],
    vel: [f32; 2],
    color: i32,
    _pad0: i32,
    _pad1: i32,
    _pad2: i32,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct SimParams {
    global_speed: f32,
    dt: f32,
    friction: f32,
    r_max: f32,
    aspect_ratio: f32,
    softness: f32,
    _pad1: f32,
    _pad2: f32,
    matrix: [[f32; 4]; 9],
    colors: [[f32; 4]; 6],
    sizes: [[f32; 4]; 2],
}

impl SimParams {
    fn from_state(state: &State, aspect_ratio: f32) -> Self {
        let [a,b,c,d,e,f] = state.sizes;
        Self { global_speed: state.global_speed, dt: STEP.as_secs_f32(), friction: 0.85, r_max: 0.2,
            aspect_ratio, softness: state.softness, _pad1: 0.0, _pad2: 0.0,
            matrix: state.packed_matrix(), colors: state.colors.unwrap_or(control::COLORS), sizes: [[a,b,c,d],[e,f,0.0,0.0]] }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct Vertex {
    pos: [f32; 2],
}

const VERTICES: &[Vertex] = &[
    Vertex { pos: [-1.0, -1.0] },
    Vertex { pos: [ 1.0, -1.0] },
    Vertex { pos: [-1.0,  1.0] },
    Vertex { pos: [ 1.0,  1.0] },
];
const INDICES: &[u16] = &[0, 1, 2, 1, 3, 2];

const STEP: Duration = Duration::from_nanos(16_666_667);

// Bound catch-up after suspend, occlusion or a slow GPU. Keep sub-step time
// between callbacks so a 144 Hz output advances the same physics as a 60 Hz one.
fn steps_due(remainder: &mut Duration, elapsed: Duration) -> usize {
    *remainder += elapsed.min(STEP * 4);
    let steps = (remainder.as_nanos() / STEP.as_nanos()) as u32;
    *remainder -= STEP * steps;
    steps as usize
}

#[test]
fn physics_uses_elapsed_time_and_bounds_catch_up() {
    for hz in [30, 60, 144] {
        let mut rem = Duration::ZERO;
        let steps: usize = (0..hz).map(|_| steps_due(&mut rem, Duration::from_secs_f64(1.0 / hz as f64))).sum();
        assert!((59..=60).contains(&steps));
        assert_eq!(steps_due(&mut rem, Duration::from_secs(30)), 4);
    }
}

struct WgpuLayer {
    registry_state: RegistryState,
    output_state: OutputState,

    exit: bool,
    width: u32,
    height: u32,
    // Rust drops fields in declaration order. The raw wl_surface and display
    // passed to wgpu must remain alive until its surface has been destroyed.
    surface: wgpu::Surface<'static>,
    layer: LayerSurface,

    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    
    // WGPU State
    render_pipeline: wgpu::RenderPipeline,
    compute_pipeline: wgpu::ComputePipeline,
    particle_buffers: [wgpu::Buffer; 2],
    params_buffer: wgpu::Buffer,
    compute_bind_groups: [wgpu::BindGroup; 2],
    render_bind_group: wgpu::BindGroup,
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    step_num: usize,
    num_particles: u32,

    // Shared state from IPC
    shared_state: Arc<Mutex<Option<State>>>,
    params: SimParams,
    scale: u32,
    dirty: bool,
    waiting: bool, // a frame callback or surface-retry timer is outstanding
    presented: bool,
    last_draw: Option<Instant>,
    remainder: Duration,
}

impl CompositorHandler for WgpuLayer {
    fn scale_factor_changed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, surface: &wl_surface::WlSurface, factor: i32) {
        if surface.version() >= 3 && factor > 0 {
            surface.set_buffer_scale(factor);
            self.scale = factor as u32;
            self.configure_surface();
        }
    }
    fn transform_changed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _new_transform: wl_output::Transform) {}
    fn frame(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _time: u32) {
        self.waiting = false;
    }
    fn surface_enter(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _output: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _surface: &wl_surface::WlSurface, _output: &wl_output::WlOutput) {}
}

impl OutputHandler for WgpuLayer {
    fn output_state(&mut self) -> &mut OutputState { &mut self.output_state }
    fn new_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
    fn update_output(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
    fn output_destroyed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _output: wl_output::WlOutput) {}
}

impl LayerShellHandler for WgpuLayer {
    fn closed(&mut self, _conn: &Connection, _qh: &QueueHandle<Self>, _layer: &LayerSurface) {
        self.exit = true;
    }

    fn configure(
        &mut self,
        _conn: &Connection,
        _qh: &QueueHandle<Self>,
        _layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _serial: u32,
    ) {
        self.width = if configure.new_size.0 == 0 { 256 } else { configure.new_size.0 };
        self.height = if configure.new_size.1 == 0 { 256 } else { configure.new_size.1 };

        self.configure_surface();
    }
}

impl WgpuLayer {
    fn configure_surface(&mut self) {
        if self.width == 0 || self.height == 0 { return; }
        self.dirty = true;
        self.params.aspect_ratio = self.width as f32 / self.height as f32;

        let cap = self.surface.get_capabilities(&self.adapter);
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: cap.formats[0],
            view_formats: vec![cap.formats[0]],
            alpha_mode: if cap.alpha_modes.contains(&wgpu::CompositeAlphaMode::PreMultiplied) { wgpu::CompositeAlphaMode::PreMultiplied } else { cap.alpha_modes[0] },
            width: self.width * self.scale,
            height: self.height * self.scale,
            desired_maximum_frame_latency: 2,
            present_mode: wgpu::PresentMode::AutoVsync,
        };

        self.surface.configure(&self.device, &surface_config);

    }

    fn draw(&mut self, qh: &QueueHandle<Self>) -> Result<(), wgpu::SurfaceError> {
        if self.width == 0 || self.height == 0 || self.waiting {
            return Ok(());
        }

        // Apply shared state if changed
        {
            let mut state_guard = self.shared_state.lock().unwrap();
            if let Some(new_state) = state_guard.take() {
                let aspect = self.width as f32 / self.height as f32;
                let params = SimParams::from_state(&new_state, aspect);
                self.params = params;
                self.dirty = true;
            }
        }

        let moving = self.params.global_speed != 0.0;
        if !self.dirty && !moving { return Ok(()); }
        let surface_texture = self.surface.get_current_texture()?;
        if self.dirty {
            self.queue.write_buffer(&self.params_buffer, 0, bytemuck::bytes_of(&self.params));
            self.dirty = false;
        }
        let steps = if moving {
            let now = Instant::now();
            let elapsed = self.last_draw.replace(now).map_or(Duration::ZERO, |last| now - last);
            steps_due(&mut self.remainder, elapsed)
        } else {
            self.last_draw = None;
            self.remainder = Duration::ZERO;
            0
        };

        let texture_view = surface_texture.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());

        // Compute Pass
        for _ in 0..steps {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
            cpass.set_pipeline(&self.compute_pipeline);
            cpass.set_bind_group(0, &self.compute_bind_groups[self.step_num % 2], &[]);
            cpass.dispatch_workgroups((self.num_particles + 63) / 64, 1, 1);
            self.step_num ^= 1;
        }

        // Render Pass
        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &texture_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }), // Transparent background
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            rpass.set_pipeline(&self.render_pipeline);
            rpass.set_bind_group(0, &self.render_bind_group, &[]);
            rpass.set_vertex_buffer(0, self.vertex_buffer.slice(..));
            rpass.set_vertex_buffer(1, self.particle_buffers[self.step_num].slice(..));
            rpass.set_index_buffer(self.index_buffer.slice(..), wgpu::IndexFormat::Uint16);
            rpass.draw_indexed(0..INDICES.len() as u32, 0, 0..self.num_particles);
        }

        self.queue.submit(Some(encoder.finish()));
        surface_texture.present();
        if !self.presented { info!("Presented first wallpaper frame"); self.presented = true; }

        // Request next frame
        if moving {
            self.waiting = true;
            self.layer.wl_surface().frame(qh, self.layer.wl_surface().clone());
            self.layer.commit();
        }
        Ok(())
    }
}

delegate_registry!(WgpuLayer);
delegate_compositor!(WgpuLayer);
delegate_output!(WgpuLayer);
delegate_layer!(WgpuLayer);

impl ProvidesRegistryState for WgpuLayer {
    fn registry(&mut self) -> &mut RegistryState { &mut self.registry_state }
    registry_handlers![OutputState];
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env().add_directive("particle_paper=info".parse()?))
        .init();

    let conn = Connection::connect_to_env().map_err(|e| format!("Cannot connect to Wayland. Run inside a Hyprland or layer-shell session: {e}"))?;
    let endpoint = control::Endpoint::bind()?;
    let config = control::config_dir()?;
    let initial = control::load(&config.join("state.json"))?;
    let shared_state = Arc::new(Mutex::new(Some(initial.clone())));
    let (globals, event_queue) = registry_queue_init(&conn)?;
    let qh = event_queue.handle();

    let compositor = CompositorState::bind(&globals, &qh)?;
    let layer_shell = LayerShell::bind(&globals, &qh).map_err(|_| "This compositor does not support wlr-layer-shell; try Hyprland or Sway.")?;

    let surface = compositor.create_surface(&qh);
    let layer = layer_shell.create_layer_surface(&qh, surface, Layer::Background, Some("particle_paper"), None);
    layer.set_anchor(Anchor::TOP | Anchor::BOTTOM | Anchor::LEFT | Anchor::RIGHT);
    layer.set_size(0, 0);
    layer.commit();

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::all(),
        ..Default::default()
    });

    let raw_display_handle = RawDisplayHandle::Wayland(WaylandDisplayHandle::new(
        NonNull::new(conn.backend().display_ptr() as *mut _).unwrap(),
    ));
    let raw_window_handle = RawWindowHandle::Wayland(WaylandWindowHandle::new(
        NonNull::new(layer.wl_surface().id().as_ptr() as *mut _).unwrap(),
    ));

    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
            raw_display_handle,
            raw_window_handle,
        }).map_err(|e| format!("Cannot create a GPU surface for this Wayland display: {e}"))?
    };

    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: Some(&surface),
        ..Default::default()
    })).ok_or("No compatible GPU adapter found. Check your Vulkan driver installation.")?;

    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default(), None)).map_err(|e| format!("Cannot initialize a compute-capable GPU: {e}"))?;

    let compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(include_str!("compute.wgsl").into()),
    });

    let draw_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(include_str!("draw.wgsl").into()),
    });

    let num_particles = 2000;
    let mut initial_particles = Vec::with_capacity(num_particles as usize);
    for i in 0..num_particles {
        let x = (i as f32 * 0.1).sin();
        let y = (i as f32 * 0.1).cos();
        initial_particles.push(Particle {
            pos: [x, y],
            vel: [0.0, 0.0],
            color: (i % 6) as i32,
            _pad0: 0, _pad1: 0, _pad2: 0,
        });
    }

    let particle_buffers = [
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&initial_particles),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        }),
        device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: bytemuck::cast_slice(&initial_particles),
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        })
    ];

    let params = SimParams::from_state(&initial, 16.0 / 9.0);
    
    let params_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::bytes_of(&params),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    });

    let compute_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: true }, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only: false }, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
        ],
    });

    let compute_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[&compute_bind_group_layout],
        push_constant_ranges: &[],
    });

    let compute_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: Some(&compute_pipeline_layout),
        module: &compute_shader,
        entry_point: "main",
        compilation_options: Default::default(),
    });

    let compute_bind_groups = [
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &compute_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: params_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particle_buffers[0].as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particle_buffers[1].as_entire_binding() },
            ],
        }),
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &compute_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: params_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: particle_buffers[1].as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particle_buffers[0].as_entire_binding() },
            ],
        })
    ];

    let render_bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            },
        ],
    });

    let render_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[&render_bind_group_layout],
        push_constant_ranges: &[],
    });

    let cap = surface.get_capabilities(&adapter);
    let render_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&render_pipeline_layout),
        vertex: wgpu::VertexState {
            module: &draw_shader,
            entry_point: "vs_main",
            buffers: &[
                wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2],
                },
                wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Particle>() as wgpu::BufferAddress,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![1 => Float32x2, 2 => Float32x2, 3 => Sint32],
                },
            ],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &draw_shader,
            entry_point: "fs_main",
            targets: &[Some(wgpu::ColorTargetState {
                format: cap.formats[0],
                blend: Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::One,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview: None,
    });

    let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(VERTICES),
        usage: wgpu::BufferUsages::VERTEX,
    });
    
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(INDICES),
        usage: wgpu::BufferUsages::INDEX,
    });

    let render_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &render_bind_group_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: params_buffer.as_entire_binding() },
        ],
    });

    let pending = shared_state.clone();
    let mut wgpu_layer = WgpuLayer {
        registry_state: RegistryState::new(&globals),
        output_state: OutputState::new(&globals, &qh),
        exit: false,
        params,
        scale: 1,
        dirty: true,
        waiting: false,
        presented: false,
        last_draw: None,
        remainder: Duration::ZERO,
        width: 0,
        height: 0,
        layer,
        adapter,
        device,
        queue,
        surface,
        shared_state,
        
        render_pipeline,
        compute_pipeline,
        particle_buffers,
        params_buffer,
        compute_bind_groups,
        render_bind_group,
        vertex_buffer,
        index_buffer,
        step_num: 0,
        num_particles,
    };

    let mut events = calloop::EventLoop::try_new()?;
    WaylandSource::new(conn.clone(), event_queue).insert(events.handle())?;
    let stop = events.get_signal();
    let closed = stop.clone();
    events.handle().insert_idle(move |_| {
        info!("Renderer ready for control commands");
        tokio::spawn(control::serve(endpoint, config, initial, pending, stop));
    });
    let handle = events.handle();
    let mut fatal = None;
    events.run(None, &mut wgpu_layer, |app| {
        if app.exit { closed.stop(); return; }
        if let Err(e) = app.draw(&qh) {
            if e == wgpu::SurfaceError::OutOfMemory {
                fatal = Some(e.to_string());
                closed.stop();
                return;
            }
            error!("Cannot acquire wallpaper frame ({e}); retrying");
            if matches!(e, wgpu::SurfaceError::Outdated | wgpu::SurfaceError::Lost) {
                app.configure_surface();
            }
            // With no presented buffer (especially on startup) the compositor
            // need not send a frame callback. Retry independently of Wayland.
            app.waiting = true;
            if let Err(e) = handle.insert_source(Timer::from_duration(Duration::from_millis(100)), |_, _, app| {
                app.waiting = false;
                TimeoutAction::Drop
            }) {
                fatal = Some(e.to_string());
                closed.stop();
            }
        }
    })?;
    wgpu_layer.device.poll(wgpu::Maintain::Wait);
    if let Some(e) = fatal { return Err(e.into()); }

    Ok(())
}
