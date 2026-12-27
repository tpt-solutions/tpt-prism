// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Phase 2 milestone: a static colour triangle, from a vertex buffer in device
//! memory, drawn with pre-compiled SPIR-V (Vulkan) or DXIL (DX12 in a later step).
//!
//! Usage: `cargo run -p tpt-prism-gpu --example triangle -- [frames]`

#[cfg(windows)]
mod common;

#[cfg(windows)]
mod app {
    use super::common;

    use tpt_prism_command::CommandEncoder;
    use tpt_prism_gpu::shaders::{TRIANGLE_FRAGMENT, TRIANGLE_VERTEX};
    use tpt_prism_gpu::vulkan::{Device, VulkanSwapchain};
    use tpt_prism_image::memory::{upload, StorageBuffer};
    use tpt_prism_image::Format;
    use tpt_prism_pipeline::{
        with_render_pass, AttachmentDesc, BlendState, ColorBlendState, GraphicsPipelineDesc,
        LoadOp, RasterizationState, RenderPassDesc, Scissor, StoreOp, VertexAttribute,
        VertexBinding, VertexFormat, VertexInputState, Viewport,
    };
    use tpt_prism_surface::{PresentMode, Surface, Swapchain, SwapchainDesc};

    const WIDTH: u32 = 800;
    const HEIGHT: u32 = 600;

    /// Interleaved vertices: position (x, y), then colour (r, g, b).
    fn vertex_bytes() -> Vec<u8> {
        let vertices: [[f32; 5]; 3] = [
            [0.0, -0.6, 1.0, 0.0, 0.0],
            [0.6, 0.6, 0.0, 1.0, 0.0],
            [-0.6, 0.6, 0.0, 0.0, 1.0],
        ];
        vertices
            .iter()
            .flatten()
            .flat_map(|f| f.to_ne_bytes())
            .collect()
    }

    pub(super) fn run() {
        let frames = common::frame_limit(300);
        let window = common::open("tpt-prism: triangle", WIDTH, HEIGHT);
        let surface = Surface::new(window.handle).expect("valid window handle");
        let device = Device::new(window.handle, 64 << 20).expect("Vulkan device");
        println!("adapter: {}", device.adapter_name());

        let desc = SwapchainDesc {
            width: WIDTH,
            height: HEIGHT,
            present_mode: PresentMode::VSync,
        };
        let backend = VulkanSwapchain::new(device.clone(), desc).expect("swapchain");
        let mut swapchain = Swapchain::new(surface, Box::new(backend), desc).expect("swapchain");

        let mut memory = device.memory();
        let bytes = vertex_bytes();
        // Allocate in 256-byte units so the driver's alignment and size needs are met.
        let vertex_buffer =
            StorageBuffer::new(&mut memory, bytes.len().next_multiple_of(256) as u64, 256)
                .expect("vertex buffer");
        upload(&mut memory, &vertex_buffer, 0, &bytes).expect("upload");
        device
            .register_buffer(&vertex_buffer)
            .expect("register vertex buffer");

        let pass = RenderPassDesc {
            color_attachments: vec![AttachmentDesc {
                format: Format::Bgra8Unorm,
                load_op: LoadOp::Clear,
                store_op: StoreOp::Store,
            }],
            clear_color: [0.05, 0.05, 0.08, 1.0],
            ..Default::default()
        };
        let pipeline_desc = |vertex_shader, fragment_shader| GraphicsPipelineDesc {
            vertex_shader,
            fragment_shader,
            vertex_input: VertexInputState {
                bindings: vec![VertexBinding {
                    binding: 0,
                    stride: 20,
                }],
                attributes: vec![
                    VertexAttribute {
                        location: 0,
                        binding: 0,
                        format: VertexFormat::Float32x2,
                        offset: 0,
                    },
                    VertexAttribute {
                        location: 1,
                        binding: 0,
                        format: VertexFormat::Float32x3,
                        offset: 8,
                    },
                ],
            },
            rasterization: RasterizationState::default(),
            depth_stencil: None,
            color_blend: ColorBlendState {
                blend: BlendState::Disabled,
                write_mask: Default::default(),
            },
            viewport: Viewport {
                x: 0.0,
                y: 0.0,
                width: WIDTH as f32,
                height: HEIGHT as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            },
            scissor: Scissor {
                x: 0,
                y: 0,
                width: WIDTH,
                height: HEIGHT,
            },
            subpass: 0,
            bind_group_layouts: Vec::new(),
        };

        with_render_pass(pass, |rp| {
            device.register_render_pass(&rp).expect("render pass");
            let pipeline = rp
                .create_graphics_pipeline(pipeline_desc(TRIANGLE_VERTEX, TRIANGLE_FRAGMENT))
                .expect("pipeline description");
            device.register_pipeline(&pipeline).expect("pipeline");
            let fb = rp.create_external_framebuffer((WIDTH, HEIGHT));

            let mut drawn = 0u32;
            while drawn < frames && common::pump_messages() {
                let frame = swapchain.acquire_next_image().expect("acquire");
                let mut pass_encoder = CommandEncoder::new().begin_render_pass(&rp, &fb);
                pass_encoder.bind_pipeline(&pipeline);
                pass_encoder.bind_vertex_buffer(0, &vertex_buffer);
                pass_encoder.draw(3, 1);
                let commands = pass_encoder.end().finish();
                let _presented = frame
                    .submit(&commands)
                    .expect("submit")
                    .present()
                    .expect("present");
                drawn += 1;
            }
            println!("rendered {drawn} frames");
        })
        .expect("pass description");
    }
}

#[cfg(windows)]
fn main() {
    app::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("this example currently runs on Windows only");
}
