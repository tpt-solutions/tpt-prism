// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Headless Vulkan stencil: reference values, wrapping and inverting updates, and write masks.
//! Stencil values are observed through colour. The first pass writes stencil and no colour;
//! the second pass draws the triangle with a stencil test, so the readback shows which pixels
//! passed. No window is needed. A machine without a Vulkan loader or adapter skips these tests.

#![cfg(any(windows, target_os = "linux"))]

use std::rc::Rc;
use tpt_prism_command::CommandEncoder;
use tpt_prism_gpu::shaders::{TRIANGLE_FRAGMENT, TRIANGLE_VERTEX};
use tpt_prism_gpu::vulkan::Device;
use tpt_prism_gpu::GpuError;
use tpt_prism_image::memory::{upload, StorageBuffer};
use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};
use tpt_prism_pipeline::{
    with_render_pass, AttachmentDesc, BlendState, ColorBlendState, ColorWriteMask, CompareOp,
    DepthStencilState, GraphicsPipelineDesc, LoadOp, RasterizationState, RenderPassDesc, Scissor,
    StencilFaceState, StencilOp, StencilState, StoreOp, VertexAttribute, VertexBinding,
    VertexFormat, VertexInputState, Viewport,
};

const SIZE: u32 = 64;

/// Interleaved vertices: position (x, y), then colour (r, g, b). The triangle covers the centre.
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

/// Stencil state for a pass that updates the stored value with `pass_op` and always passes.
fn update(pass_op: StencilOp) -> StencilFaceState {
    StencilFaceState {
        compare: CompareOp::Always,
        fail_op: StencilOp::Keep,
        pass_op,
        depth_fail_op: StencilOp::Keep,
    }
}

/// Stencil state for a pass that tests the stored value and leaves it unchanged.
fn test(compare: CompareOp) -> StencilFaceState {
    StencilFaceState {
        compare,
        fail_op: StencilOp::Keep,
        pass_op: StencilOp::Keep,
        depth_fail_op: StencilOp::Keep,
    }
}

/// Two-sided stencil with the same face state on both sides.
fn two_sided(face: StencilFaceState, write_mask: u8) -> StencilState {
    StencilState {
        front: face,
        back: face,
        read_mask: 0xff,
        write_mask,
    }
}

/// Depth testing is off; only the stencil test and update apply.
fn stencil_only(stencil: StencilState) -> DepthStencilState {
    DepthStencilState {
        depth_test: false,
        depth_write: false,
        depth_compare: CompareOp::Always,
        stencil: Some(stencil),
    }
}

/// Colour is cleared every pass. The depth-stencil load op is chosen per pass.
fn pass(depth_load: LoadOp) -> RenderPassDesc {
    RenderPassDesc {
        color_attachments: vec![AttachmentDesc {
            format: Format::Rgba8Unorm,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
        }],
        depth_attachment: Some(AttachmentDesc {
            format: Format::Depth24UnormStencil8,
            load_op: depth_load,
            store_op: StoreOp::Store,
        }),
        clear_depth: 1.0,
        ..Default::default()
    }
}

fn pipeline_desc(
    depth_stencil: DepthStencilState,
    write_mask: ColorWriteMask,
) -> GraphicsPipelineDesc {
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
        depth_stencil: Some(depth_stencil),
        color_blend: ColorBlendState {
            blend: BlendState::Disabled,
            write_mask,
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

/// Device and resources shared by the tests. `None` means no Vulkan device here.
struct Fixture {
    device: Rc<Device>,
    colour: Texture,
    depth: Texture,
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
    let desc = |format| TextureDesc {
        width: SIZE,
        height: SIZE,
        array_layers: 1,
        mip_levels: 1,
        format,
    };
    let colour = Texture::new(&mut texture_memory, desc(Format::Rgba8Unorm)).expect("colour");
    device.register_texture(&colour).expect("register colour");
    let depth = Texture::new(&mut texture_memory, desc(Format::Depth24UnormStencil8))
        .expect("depth-stencil");
    device.register_texture(&depth).expect("register depth");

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
        colour,
        depth,
        vertices,
    })
}

/// Runs one render pass that draws the triangle `draws` times with `depth_stencil`, sets the
/// stencil reference if given, and returns the colour target's texels.
fn run(
    fx: &Fixture,
    depth_load: LoadOp,
    depth_stencil: DepthStencilState,
    write_mask: ColorWriteMask,
    draws: u32,
    reference: Option<u32>,
) -> Vec<u8> {
    let device = &fx.device;
    with_render_pass(pass(depth_load), |rp| {
        device.register_render_pass(&rp).expect("render pass");
        let pipeline = rp
            .create_graphics_pipeline(pipeline_desc(depth_stencil, write_mask))
            .expect("pipeline description");
        device.register_pipeline(&pipeline).expect("pipeline");
        let full = SubresourceRange {
            base_mip: 0,
            mip_count: 1,
            base_layer: 0,
            layer_count: 1,
        };
        let colour = fx.colour.view(full).expect("colour view");
        let depth = fx.depth.view(full).expect("depth view");
        let fb = rp
            .create_framebuffer(vec![colour, depth])
            .expect("framebuffer");
        device
            .register_framebuffer(&fb, &rp)
            .expect("framebuffer registration");

        let mut encoder = CommandEncoder::new().begin_render_pass(&rp, &fb);
        encoder.bind_pipeline(&pipeline);
        encoder.bind_vertex_buffer(0, &fx.vertices);
        if let Some(value) = reference {
            encoder.set_stencil_reference(value);
        }
        for _ in 0..draws {
            encoder.draw(3, 1);
        }
        let commands = encoder.end().finish();
        device.execute(&commands).expect("execute");
        device.read_texture(&fx.colour).expect("readback")
    })
    .expect("render pass")
}

fn texel(bytes: &[u8], x: u32, y: u32) -> [u8; 4] {
    let i = ((y * SIZE + x) * 4) as usize;
    [bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]
}

/// The triangle's centre passed the stencil test: it is opaque.
fn assert_centre_drawn(pixels: &[u8], what: &str) {
    let centre = texel(pixels, SIZE / 2, SIZE / 2);
    assert_eq!(centre[3], 255, "{what}: centre should be drawn");
}

/// No pixel passed the stencil test: every texel is still transparent.
fn assert_nothing_drawn(pixels: &[u8], what: &str) {
    assert!(
        pixels.iter().all(|&b| b == 0),
        "{what}: nothing should be drawn"
    );
}

#[test]
fn reference_value_selects_the_pixels_that_pass() {
    let Some(fx) = fixture() else { return };
    // Replace writes the reference (1) inside the triangle and no colour is written.
    let set = stencil_only(two_sided(update(StencilOp::Replace), 0xff));
    run(&fx, LoadOp::Clear, set, ColorWriteMask::NONE, 1, Some(1));

    let hit = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(1),
    );
    assert_centre_drawn(&hit, "reference 1 matches stored 1");

    let miss = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(2),
    );
    assert_nothing_drawn(&miss, "reference 2 does not match stored 1");
}

#[test]
fn increment_wrap_counts_repeated_draws() {
    let Some(fx) = fixture() else { return };
    // Two draws over the same pixels increment the stored value twice: 0 -> 1 -> 2.
    let inc = stencil_only(two_sided(update(StencilOp::IncrementWrap), 0xff));
    run(&fx, LoadOp::Clear, inc, ColorWriteMask::NONE, 2, Some(0));

    let two = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(2),
    );
    assert_centre_drawn(&two, "stored value is 2");

    let one = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(1),
    );
    assert_nothing_drawn(&one, "stored value is not 1");
}

#[test]
fn invert_toggles_parity_for_even_odd_fill() {
    let Some(fx) = fixture() else { return };
    // Two inverting draws return the stored value to 0, the even-odd "outside" state.
    let invert = stencil_only(two_sided(update(StencilOp::Invert), 0xff));
    run(&fx, LoadOp::Clear, invert, ColorWriteMask::NONE, 2, Some(0));

    let even = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(0),
    );
    assert_centre_drawn(&even, "even count: stored value is 0");

    let odd = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(1),
    );
    assert_nothing_drawn(&odd, "even count: stored value is not 1");
}

#[test]
fn stencil_write_mask_zero_leaves_the_stored_value_unchanged() {
    let Some(fx) = fixture() else { return };
    // The update would increment, but the write mask blocks every bit.
    let masked = stencil_only(two_sided(update(StencilOp::IncrementWrap), 0x00));
    run(&fx, LoadOp::Clear, masked, ColorWriteMask::NONE, 1, Some(0));

    let still_zero = run(
        &fx,
        LoadOp::Load,
        stencil_only(two_sided(test(CompareOp::Equal), 0x00)),
        ColorWriteMask::ALL,
        1,
        Some(0),
    );
    assert_centre_drawn(&still_zero, "write mask 0 keeps stored 0");
}
