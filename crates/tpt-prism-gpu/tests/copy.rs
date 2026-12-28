// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Headless Vulkan texture copies: a copied texture reads back the same as its source, and a
//! copy leaves both textures usable by later passes. No window is needed. A machine without a
//! Vulkan loader or adapter skips these tests.

#![cfg(any(windows, target_os = "linux"))]

use std::rc::Rc;
use tpt_prism_command::CommandEncoder;
use tpt_prism_gpu::shaders::{TRIANGLE_FRAGMENT, TRIANGLE_VERTEX};
use tpt_prism_gpu::vulkan::Device;
use tpt_prism_gpu::GpuError;
use tpt_prism_image::memory::{upload, StorageBuffer};
use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};
use tpt_prism_pipeline::{
    with_render_pass, AttachmentDesc, BlendState, ColorBlendState, ColorWriteMask,
    GraphicsPipelineDesc, LoadOp, RasterizationState, RenderPassDesc, Scissor, StoreOp,
    VertexAttribute, VertexBinding, VertexFormat, VertexInputState, Viewport,
};

const SIZE: u32 = 64;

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

fn pass(load: LoadOp) -> RenderPassDesc {
    RenderPassDesc {
        color_attachments: vec![AttachmentDesc {
            format: Format::Rgba8Unorm,
            load_op: load,
            store_op: StoreOp::Store,
        }],
        clear_color: [0.0; 4],
        ..Default::default()
    }
}

fn pipeline_desc() -> GraphicsPipelineDesc {
    GraphicsPipelineDesc {
        vertex_shader: TRIANGLE_VERTEX,
        fragment_shader: TRIANGLE_FRAGMENT,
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
            write_mask: ColorWriteMask::ALL,
        },
        viewport: Viewport {
            x: 0.0,
            y: 0.0,
            width: SIZE as f32,
            height: SIZE as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        },
        scissor: Scissor {
            x: 0,
            y: 0,
            width: SIZE,
            height: SIZE,
        },
        subpass: 0,
        bind_group_layouts: Vec::new(),
    }
}

/// Device, two colour textures and the triangle's vertices. `None` means no Vulkan device.
struct Fixture {
    device: Rc<Device>,
    a: Texture,
    b: Texture,
    vertices: StorageBuffer,
}

fn fixture() -> Option<Fixture> {
    let device = match Device::new_headless(64 << 20) {
        Ok(device) => device,
        Err(GpuError::Loader(msg)) => {
            eprintln!("skipping: no Vulkan loader ({msg})");
            return None;
        }
        Err(GpuError::NoSuitableAdapter) => {
            eprintln!("skipping: no Vulkan adapter");
            return None;
        }
        Err(other) => panic!("headless device: {other}"),
    };
    let mut texture_memory = device.texture_memory();
    let desc = TextureDesc {
        width: SIZE,
        height: SIZE,
        array_layers: 1,
        mip_levels: 1,
        format: Format::Rgba8Unorm,
    };
    let a = Texture::new(&mut texture_memory, desc).expect("texture a");
    device.register_texture(&a).expect("register a");
    let b = Texture::new(&mut texture_memory, desc).expect("texture b");
    device.register_texture(&b).expect("register b");

    let mut memory = device.memory();
    let bytes = vertex_bytes();
    let vertices = StorageBuffer::new(&mut memory, bytes.len().next_multiple_of(256) as u64, 256)
        .expect("vertex buffer");
    upload(&mut memory, &vertices, 0, &bytes).expect("upload");
    device
        .register_buffer(&vertices)
        .expect("register vertices");
    Some(Fixture {
        device,
        a,
        b,
        vertices,
    })
}

/// One render pass into `target`, optionally drawing the triangle, then reads `target` back.
fn render(fx: &Fixture, target: &Texture, load: LoadOp, draw: bool) -> Vec<u8> {
    let device = &fx.device;
    with_render_pass(pass(load), |rp| {
        device.register_render_pass(&rp).expect("render pass");
        let pipeline = rp
            .create_graphics_pipeline(pipeline_desc())
            .expect("pipeline description");
        device.register_pipeline(&pipeline).expect("pipeline");
        let view = target
            .view(SubresourceRange {
                base_mip: 0,
                mip_count: 1,
                base_layer: 0,
                layer_count: 1,
            })
            .expect("view");
        let fb = rp.create_framebuffer(vec![view]).expect("framebuffer");
        device
            .register_framebuffer(&fb, &rp)
            .expect("framebuffer registration");

        let mut encoder = CommandEncoder::new().begin_render_pass(&rp, &fb);
        if draw {
            encoder.bind_pipeline(&pipeline);
            encoder.bind_vertex_buffer(0, &fx.vertices);
            encoder.draw(3, 1);
        }
        let commands = encoder.end().finish();
        device.execute(&commands).expect("execute");
        device.read_texture(target).expect("readback")
    })
    .expect("render pass")
}

#[test]
fn copy_reads_back_the_same_texels_as_its_source() {
    let Some(fx) = fixture() else { return };
    let source = render(&fx, &fx.a, LoadOp::Clear, true);
    assert!(
        source.iter().any(|&b| b != 0),
        "source should contain the triangle"
    );

    let copy = CommandEncoder::new()
        .copy_texture(&fx.a, &fx.b, SIZE, SIZE)
        .finish();
    fx.device.execute(&copy).expect("copy");
    let copied = fx.device.read_texture(&fx.b).expect("readback of copy");
    assert_eq!(source, copied);
}

#[test]
fn copied_texture_can_be_loaded_and_drawn_into_afterwards() {
    let Some(fx) = fixture() else { return };
    let source = render(&fx, &fx.a, LoadOp::Clear, true);
    let copy = CommandEncoder::new()
        .copy_texture(&fx.a, &fx.b, SIZE, SIZE)
        .finish();
    fx.device.execute(&copy).expect("copy");

    // Loading the destination after the copy must keep the copied texels, which needs the
    // destination back in the colour attachment layout that the pass expects.
    let loaded = render(&fx, &fx.b, LoadOp::Load, false);
    assert_eq!(source, loaded);

    // The source is still readable and unchanged after the copy.
    let source_again = fx.device.read_texture(&fx.a).expect("readback of source");
    assert_eq!(source, source_again);
}
