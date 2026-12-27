// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Phase 4 milestone: a rotating, depth-tested, textured cube.
//!
//! The texture is a checkerboard PNG loaded from `examples/assets/checker.png`,
//! uploaded through a staging buffer.
//! Set 0 holds the camera uniform. Set 1 holds the texture and the sampler.
//!
//! Usage: `cargo run -p tpt-prism-gpu --example cube -- [frames]`

#[cfg(windows)]
mod common;

#[cfg(windows)]
mod app {
    use super::common;

    use tpt_prism_command::{CommandEncoder, IndexType};
    use tpt_prism_gpu::shaders::{CUBE_VERTEX, TEXTURED_FRAGMENT};
    use tpt_prism_gpu::vulkan::{Device, VulkanSwapchain};
    use tpt_prism_image::memory::{upload, StorageBuffer};
    use tpt_prism_image::uniform::{Mat4, UniformBuffer};
    use tpt_prism_image::{Format, Sampler, SubresourceRange, Texture, TextureDesc};
    use tpt_prism_pipeline::bindings::{
        BindGroup, BindGroupLayout, BindingEntry, BindingResource, BindingType,
    };
    use tpt_prism_pipeline::{
        with_render_pass, AttachmentDesc, BlendState, ColorBlendState, CompareOp,
        DepthStencilState, GraphicsPipelineDesc, LoadOp, RasterizationState, RenderPassDesc,
        Scissor, StoreOp, VertexAttribute, VertexBinding, VertexFormat, VertexInputState, Viewport,
    };
    use tpt_prism_surface::{PresentMode, Surface, Swapchain, SwapchainDesc};

    const WIDTH: u32 = 800;
    const HEIGHT: u32 = 600;

    /// Six faces of a unit cube, four corners each, with a uv per corner.
    fn vertex_bytes() -> Vec<u8> {
        const S: f32 = 0.5;
        // Corners of each face, seen from outside.
        let faces: [[[f32; 3]; 4]; 6] = [
            [[-S, -S, S], [S, -S, S], [S, S, S], [-S, S, S]],
            [[S, -S, -S], [-S, -S, -S], [-S, S, -S], [S, S, -S]],
            [[S, -S, S], [S, -S, -S], [S, S, -S], [S, S, S]],
            [[-S, -S, -S], [-S, -S, S], [-S, S, S], [-S, S, -S]],
            [[-S, S, S], [S, S, S], [S, S, -S], [-S, S, -S]],
            [[-S, -S, -S], [S, -S, -S], [S, -S, S], [-S, -S, S]],
        ];
        let uvs = [[0.0f32, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
        faces
            .iter()
            .flat_map(|face| face.iter().zip(uvs.iter()))
            .flat_map(|(p, uv)| [p[0], p[1], p[2], uv[0], uv[1]])
            .flat_map(|f| f.to_ne_bytes())
            .collect()
    }

    /// Two triangles per face, 36 indices in total.
    fn index_bytes() -> Vec<u8> {
        (0..6u16)
            .flat_map(|face| {
                let b = face * 4;
                [b, b + 1, b + 2, b + 2, b + 3, b]
            })
            .flat_map(|i| i.to_ne_bytes())
            .collect()
    }

    /// Loads an 8-bit RGBA PNG from `examples/assets/`. Returns width, height and texels.
    fn load_png(name: &str) -> (u32, u32, Vec<u8>) {
        let path = format!("{}/examples/assets/{name}", env!("CARGO_MANIFEST_DIR"));
        let file = std::fs::File::open(&path).unwrap_or_else(|e| panic!("open {path}: {e}"));
        let mut reader = png::Decoder::new(std::io::BufReader::new(file))
            .read_info()
            .expect("PNG header");
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).expect("PNG pixels");
        assert!(
            info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight,
            "expected an 8-bit RGBA PNG"
        );
        buf.truncate(info.buffer_size());
        (info.width, info.height, buf)
    }

    fn round_up_256(n: usize) -> u64 {
        n.next_multiple_of(256) as u64
    }

    fn round_up_512(n: usize) -> u64 {
        n.next_multiple_of(512) as u64
    }

    pub(super) fn run() {
        let frames = common::frame_limit(600);
        let window = common::open("tpt-prism: cube", WIDTH, HEIGHT);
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

        // Geometry.
        let vertex_data = vertex_bytes();
        let vertex_buffer = StorageBuffer::new(&mut memory, round_up_256(vertex_data.len()), 256)
            .expect("vertices");
        upload(&mut memory, &vertex_buffer, 0, &vertex_data).expect("upload vertices");
        device
            .register_buffer(&vertex_buffer)
            .expect("register vertices");

        let index_data = index_bytes();
        let index_buffer =
            StorageBuffer::new(&mut memory, round_up_256(index_data.len()), 256).expect("indices");
        upload(&mut memory, &index_buffer, 0, &index_data).expect("upload indices");
        device
            .register_buffer(&index_buffer)
            .expect("register indices");

        // Texture: allocate, stage the texels, copy them in, then register the image.
        let (tex_width, tex_height, texels) = load_png("checker.png");
        let mut texture_memory = device.texture_memory();
        let texture = Texture::new(
            &mut texture_memory,
            TextureDesc {
                width: tex_width,
                height: tex_height,
                array_layers: 1,
                mip_levels: 1,
                format: Format::Rgba8Unorm,
            },
        )
        .expect("texture");
        let staging =
            StorageBuffer::new(&mut memory, round_up_512(texels.len()), 512).expect("staging");
        upload(&mut memory, &staging, 0, &texels).expect("upload texels");
        device.register_buffer(&staging).expect("register staging");
        device.register_texture(&texture).expect("register texture");
        device
            .upload_texture(&texture, &staging)
            .expect("texture copy");
        let full = SubresourceRange {
            base_mip: 0,
            mip_count: 1,
            base_layer: 0,
            layer_count: 1,
        };
        let view = texture.view(full).expect("view");

        // Uniform camera matrix, rewritten every frame.
        let uniform = UniformBuffer::new(&mut memory, 64).expect("uniform");
        device
            .register_buffer(uniform.buffer())
            .expect("register uniform");

        let layout_camera = BindGroupLayout::new(vec![BindingEntry {
            binding: 0,
            ty: BindingType::UniformBuffer,
        }])
        .expect("camera layout");
        let layout_texture = BindGroupLayout::new(vec![
            BindingEntry {
                binding: 1,
                ty: BindingType::SampledTexture,
            },
            BindingEntry {
                binding: 2,
                ty: BindingType::Sampler,
            },
        ])
        .expect("texture layout");
        let group_camera = BindGroup::new(
            &layout_camera,
            vec![(
                0,
                BindingResource::UniformBuffer(uniform.buffer().allocation()),
            )],
        )
        .expect("camera group");
        let group_texture = BindGroup::new(
            &layout_texture,
            vec![
                (1, BindingResource::SampledTexture(view)),
                (2, BindingResource::Sampler(Sampler::linear_clamp_to_edge())),
            ],
        )
        .expect("texture group");
        device
            .register_bind_group(&group_camera, &layout_camera)
            .expect("register camera group");
        device
            .register_bind_group(&group_texture, &layout_texture)
            .expect("register texture group");

        let pass = RenderPassDesc {
            color_attachments: vec![AttachmentDesc {
                format: Format::Bgra8Unorm,
                load_op: LoadOp::Clear,
                store_op: StoreOp::Store,
            }],
            clear_color: [0.05, 0.05, 0.08, 1.0],
            depth_attachment: Some(AttachmentDesc {
                format: Format::Depth32Float,
                load_op: LoadOp::Clear,
                store_op: StoreOp::DontCare,
            }),
            clear_depth: 1.0,
            ..Default::default()
        };
        let pipeline_desc = GraphicsPipelineDesc {
            vertex_shader: CUBE_VERTEX,
            fragment_shader: TEXTURED_FRAGMENT,
            vertex_input: VertexInputState {
                bindings: vec![VertexBinding {
                    binding: 0,
                    stride: 20,
                }],
                attributes: vec![
                    VertexAttribute {
                        location: 0,
                        binding: 0,
                        format: VertexFormat::Float32x3,
                        offset: 0,
                    },
                    VertexAttribute {
                        location: 1,
                        binding: 0,
                        format: VertexFormat::Float32x2,
                        offset: 12,
                    },
                ],
            },
            rasterization: RasterizationState::default(),
            depth_stencil: Some(DepthStencilState {
                depth_test: true,
                depth_write: true,
                depth_compare: CompareOp::Less,
                stencil: None,
            }),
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
            bind_group_layouts: vec![layout_camera.clone(), layout_texture.clone()],
        };
        let projection = Mat4::perspective_rh_zo(
            std::f32::consts::FRAC_PI_3,
            WIDTH as f32 / HEIGHT as f32,
            0.1,
            10.0,
        );

        with_render_pass(pass, |rp| {
            device.register_render_pass(&rp).expect("render pass");
            let pipeline = rp
                .create_graphics_pipeline(pipeline_desc)
                .expect("pipeline description");
            device.register_pipeline(&pipeline).expect("pipeline");
            let fb = rp.create_external_framebuffer((WIDTH, HEIGHT));

            let mut drawn = 0u32;
            while drawn < frames && common::pump_messages() {
                let frame = swapchain.acquire_next_image().expect("acquire");
                // The previous frame has finished (acquire waited on it), so the uniform is free to write.
                let angle = drawn as f32 * 0.02;
                let mvp = projection
                    .multiply(Mat4::translation(0.0, 0.0, -3.0))
                    .multiply(Mat4::rotation_x(angle * 0.7))
                    .multiply(Mat4::rotation_y(angle));
                uniform
                    .update_mat4(&mut memory, &mvp)
                    .expect("uniform update");

                let mut encoder = CommandEncoder::new().begin_render_pass(&rp, &fb);
                encoder.bind_pipeline(&pipeline);
                encoder.bind_vertex_buffer(0, &vertex_buffer);
                encoder.bind_index_buffer(&index_buffer, IndexType::U16);
                encoder.bind_group(0, &group_camera);
                encoder.bind_group(1, &group_texture);
                encoder.draw_indexed(36, 1);
                let commands = encoder.end().finish();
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
