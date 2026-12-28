// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Headless Vulkan resource release: a texture freed and reallocated at the same place shows
//! its new contents, and per-frame bind groups do not exhaust the descriptor pool. A machine
//! without a Vulkan loader or adapter skips these tests.

#![cfg(any(windows, target_os = "linux"))]

use std::rc::Rc;
use tpt_prism_command::CommandEncoder;
use tpt_prism_gpu::vulkan::Device;
use tpt_prism_gpu::GpuError;
use tpt_prism_image::memory::StorageBuffer;
use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};
use tpt_prism_pipeline::bindings::{
    BindGroup, BindGroupLayout, BindingEntry, BindingResource, BindingType,
};
use tpt_prism_pipeline::{with_render_pass, AttachmentDesc, LoadOp, RenderPassDesc, StoreOp};

const SIZE: u32 = 8;

fn device() -> Option<Rc<Device>> {
    match Device::new_headless(16 << 20) {
        Ok(device) => Some(device),
        Err(GpuError::Loader(msg)) => {
            eprintln!("skipping: no Vulkan loader ({msg})");
            None
        }
        Err(GpuError::NoSuitableAdapter) => {
            eprintln!("skipping: no Vulkan adapter");
            None
        }
        Err(other) => panic!("headless device: {other}"),
    }
}

/// Clears a registered RGBA8 texture to `colour` and returns its texels.
fn clear_to(device: &Device, target: &Texture, colour: [f32; 4]) -> Vec<u8> {
    let desc = RenderPassDesc {
        color_attachments: vec![AttachmentDesc {
            format: Format::Rgba8Unorm,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
        }],
        clear_color: colour,
        ..Default::default()
    };
    with_render_pass(desc, |rp| {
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
        device.read_texture(target).expect("readback")
    })
    .expect("render pass")
}

#[test]
fn reallocated_texture_shows_its_new_contents() {
    let Some(device) = device() else { return };
    let desc = TextureDesc {
        width: SIZE,
        height: SIZE,
        array_layers: 1,
        mip_levels: 1,
        format: Format::Rgba8Unorm,
    };
    let mut memory = device.texture_memory();
    let first = Texture::new(&mut memory, desc).expect("first");
    device.register_texture(&first).expect("register first");
    let red = clear_to(&device, &first, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(&red[..4], &[255, 0, 0, 255]);

    let first_range = first.allocation();
    device.release_texture(&first).expect("release");
    first.free(&mut memory);

    // The same size lands on the same range, so the registry key matches the old entry.
    let second = Texture::new(&mut memory, desc).expect("second");
    assert_eq!(
        first_range,
        second.allocation(),
        "test needs a reused range"
    );
    device.register_texture(&second).expect("register second");
    let green = clear_to(&device, &second, [0.0, 1.0, 0.0, 1.0]);
    assert_eq!(&green[..4], &[0, 255, 0, 255], "stale image was reused");
}

#[test]
fn per_frame_bind_groups_do_not_exhaust_the_descriptor_pool() {
    let Some(device) = device() else { return };
    let layout = BindGroupLayout::new(vec![BindingEntry {
        binding: 0,
        ty: BindingType::UniformBuffer,
    }])
    .expect("layout");
    let mut memory = device.memory();
    // The pool holds 1024 sets. Each cycle allocates a buffer, binds it and releases it.
    for _ in 0..1500 {
        let buffer = StorageBuffer::new(&mut memory, 256, 256).expect("buffer");
        device.register_buffer(&buffer).expect("register buffer");
        let group = BindGroup::new(
            &layout,
            vec![(0, BindingResource::UniformBuffer(buffer.allocation()))],
        )
        .expect("bind group");
        device
            .register_bind_group(&group, &layout)
            .expect("bind group registration");
        device.release_buffer(&buffer).expect("release buffer");
        buffer.free(&mut memory);
    }
}
