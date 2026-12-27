// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Headless Vulkan: offscreen colour rendering, colour write masks, load ops and readback.
//! No window is needed. A machine without a Vulkan loader or adapter skips these tests.

#![cfg(any(windows, target_os = "linux"))]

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
use std::rc::Rc;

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

fn pipeline_desc(blend: BlendState, write_mask: ColorWriteMask) -> GraphicsPipelineDesc {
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
        color_blend: ColorBlendState { blend, write_mask },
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

/// Device and resources shared by the tests. `None` means no Vulkan device here.
struct Fixture {
    device: Rc<Device>,
    target: Texture,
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
    let mut memory = device.memory();
    let target = Texture::new(
        &mut memory,
        TextureDesc {
            width: SIZE,
            height: SIZE,
            array_layers: 1,
            mip_levels: 1,
            format: Format::Rgba8Unorm,
        },
    )
    .expect("target texture");
    device.register_texture(&target).expect("register target");

    let bytes = vertex_bytes();
    let vertices = StorageBuffer::new(&mut memory, bytes.len().next_multiple_of(256) as u64, 256)
        .expect("vertex buffer");
    upload(&mut memory, &vertices, 0, &bytes).expect("upload");
    device.register_buffer(&vertices).expect("register vertices");
    Some(Fixture {
        device,
        target,
        vertices,
    })
}

/// Renders one pass into the target and returns the target's texels.
/// With `draw` set the triangle is drawn; without it the pass only loads or clears.
fn render(
    fx: &Fixture,
    load: LoadOp,
    draw: bool,
    blend: BlendState,
    write_mask: ColorWriteMask,
) -> Vec<u8> {
    let device = &fx.device;
    with_render_pass(pass(load), |rp| {
        device.register_render_pass(&rp).expect("render pass");
        let pipeline = rp
            .create_graphics_pipeline(pipeline_desc(blend, write_mask))
            .expect("pipeline description");
        device.register_pipeline(&pipeline).expect("pipeline");
        let view = fx
            .target
            .view(SubresourceRange {
                base_mip: 0,
                mip_count: 1,
                base_layer: 0,
                layer_count: 1,
            })
            .expect("target view");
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
        device.read_texture(&fx.target).expect("readback")
    })
    .expect("render pass")
}

fn texel(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
}

#[test]
#[ignore = "blocked: images need device-local memory, but prism allocates every resource from one host-visible block, and an NVIDIA RTX 3050 (driver 610.88) offers no host-visible type for images"]
fn triangle_is_read_back_from_an_offscreen_target() {
    let Some(fx) = fixture() else { return };
    let pixels = render(
        &fx,
        LoadOp::Clear,
        true,
        BlendState::Disabled,
        ColorWriteMask::ALL,
    );
    assert_eq!(pixels.len(), (SIZE * SIZE * 4) as usize);
    // Outside the triangle the target keeps its clear colour: transparent.
    assert_eq!(texel(&pixels, 0, 0), [0, 0, 0, 0]);
    // The centre is inside the triangle, opaque, with some colour from the vertices.
    let centre = texel(&pixels, SIZE / 2, SIZE / 2);
    assert_eq!(centre[3], 255, "centre alpha");
    assert!(centre[0] as u32 + centre[1] as u32 + centre[2] as u32 > 0, "centre colour");
}

#[test]
#[ignore = "blocked: images need device-local memory, but prism allocates every resource from one host-visible block, and an NVIDIA RTX 3050 (driver 610.88) offers no host-visible type for images"]
fn premultiplied_blend_matches_disabled_blend_for_opaque_fragments() {
    let Some(fx) = fixture() else { return };
    let plain = render(
        &fx,
        LoadOp::Clear,
        true,
        BlendState::Disabled,
        ColorWriteMask::ALL,
    );
    let blended = render(
        &fx,
        LoadOp::Clear,
        true,
        BlendState::Premultiplied,
        ColorWriteMask::ALL,
    );
    assert_eq!(plain, blended);
}

#[test]
#[ignore = "blocked: images need device-local memory, but prism allocates every resource from one host-visible block, and an NVIDIA RTX 3050 (driver 610.88) offers no host-visible type for images"]
fn colour_write_mask_none_leaves_the_target_untouched() {
    let Some(fx) = fixture() else { return };
    let pixels = render(
        &fx,
        LoadOp::Clear,
        true,
        BlendState::Disabled,
        ColorWriteMask::NONE,
    );
    assert!(pixels.iter().all(|&b| b == 0), "no channel may be written");
}

#[test]
#[ignore = "blocked: images need device-local memory, but prism allocates every resource from one host-visible block, and an NVIDIA RTX 3050 (driver 610.88) offers no host-visible type for images"]
fn load_keeps_the_contents_of_an_earlier_pass() {
    let Some(fx) = fixture() else { return };
    let first = render(
        &fx,
        LoadOp::Clear,
        true,
        BlendState::Disabled,
        ColorWriteMask::ALL,
    );
    // A later pass that loads and draws nothing must return the same texels.
    let second = render(
        &fx,
        LoadOp::Load,
        false,
        BlendState::Disabled,
        ColorWriteMask::ALL,
    );
    assert_eq!(first, second);
}

#[test]
fn headless_device_is_created_without_a_window() {
    match Device::new_headless(1 << 20) {
        Ok(_) => {}
        Err(GpuError::Loader(msg)) => eprintln!("skipping: no Vulkan loader ({msg})"),
        Err(GpuError::NoSuitableAdapter) => eprintln!("skipping: no Vulkan adapter"),
        Err(other) => panic!("headless device: {other}"),
    }
}
