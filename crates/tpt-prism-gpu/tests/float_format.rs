// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Headless Vulkan: a 32-bit float colour target clears to its colour and reads back the
//! exact float bytes. A machine without a Vulkan loader or adapter skips this test.

#![cfg(any(windows, target_os = "linux"))]

use tpt_prism_command::CommandEncoder;
use tpt_prism_gpu::vulkan::Device;
use tpt_prism_gpu::GpuError;
use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};
use tpt_prism_pipeline::{
    with_render_pass, AttachmentDesc, LoadOp, RenderPassDesc, StoreOp,
};

const SIZE: u32 = 8;
const CLEAR: [f32; 4] = [0.25, 0.5, 0.75, 1.0];

#[test]
fn rgba32_float_clear_reads_back_exact_floats() {
    let device = match Device::new_headless(16 << 20) {
        Ok(device) => device,
        Err(GpuError::Loader(msg)) => {
            eprintln!("skipping: no Vulkan loader ({msg})");
            return;
        }
        Err(GpuError::NoSuitableAdapter) => {
            eprintln!("skipping: no Vulkan adapter");
            return;
        }
        Err(other) => panic!("headless device: {other}"),
    };
    let mut texture_memory = device.texture_memory();
    let target = Texture::new(
        &mut texture_memory,
        TextureDesc {
            width: SIZE,
            height: SIZE,
            array_layers: 1,
            mip_levels: 1,
            format: Format::Rgba32Float,
        },
    )
    .expect("float target");
    device.register_texture(&target).expect("register");

    let desc = RenderPassDesc {
        color_attachments: vec![AttachmentDesc {
            format: Format::Rgba32Float,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
        }],
        clear_color: CLEAR,
        ..Default::default()
    };
    let bytes = with_render_pass(desc, |rp| {
        device.register_render_pass(&rp).expect("render pass");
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
        let commands = CommandEncoder::new()
            .begin_render_pass(&rp, &fb)
            .end()
            .finish();
        device.execute(&commands).expect("execute");
        device.read_texture(&target).expect("readback")
    })
    .expect("render pass");

    let expected: Vec<u8> = CLEAR.iter().flat_map(|f| f.to_ne_bytes()).collect();
    assert_eq!(bytes.len(), (SIZE * SIZE * 16) as usize);
    for texel in bytes.chunks_exact(16) {
        assert_eq!(texel, expected.as_slice());
    }
}
