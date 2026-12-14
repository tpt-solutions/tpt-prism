// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Opens a window and clears it to a solid colour on the Vulkan backend.
//!
//! Usage: `cargo run -p tpt-prism-gpu --example clear_window -- [frames]`
//! Prints the adapter name and the frame rate on exit.

#[cfg(windows)]
mod common;

#[cfg(windows)]
mod app {
    use super::common;

    use std::time::Instant;

    use tpt_prism_command::CommandEncoder;
    use tpt_prism_gpu::vulkan::VulkanSwapchain;
    use tpt_prism_image::Format;
    use tpt_prism_pipeline::{with_render_pass, AttachmentDesc, LoadOp, RenderPassDesc, StoreOp};
    use tpt_prism_surface::{PresentMode, Surface, Swapchain, SwapchainDesc};

    const WIDTH: u32 = 800;
    const HEIGHT: u32 = 600;

    pub(super) fn run() {
        let frames = common::frame_limit(300);
        let window = common::open("tpt-prism: clear", WIDTH, HEIGHT);
        let surface = Surface::new(window.handle).expect("valid window handle");
        let device =
            tpt_prism_gpu::vulkan::Device::new(window.handle, 64 << 20).expect("Vulkan device");
        println!("adapter: {}", device.adapter_name());

        let desc = SwapchainDesc {
            width: WIDTH,
            height: HEIGHT,
            present_mode: PresentMode::VSync,
        };
        let backend = VulkanSwapchain::new(device.clone(), desc).expect("swapchain");
        let mut swapchain = Swapchain::new(surface, Box::new(backend), desc).expect("swapchain");

        let pass = RenderPassDesc {
            color_attachments: vec![AttachmentDesc {
                format: Format::Bgra8Unorm,
                load_op: LoadOp::Clear,
                store_op: StoreOp::Store,
            }],
            clear_color: [0.2, 0.4, 0.8, 1.0],
            ..Default::default()
        };
        with_render_pass(pass, |rp| {
            device.register_render_pass(&rp).expect("render pass");
            let fb = rp.create_external_framebuffer((WIDTH, HEIGHT));
            let started = Instant::now();
            let mut drawn = 0u32;
            while drawn < frames && common::pump_messages() {
                let frame = swapchain.acquire_next_image().expect("acquire");
                let commands = CommandEncoder::new()
                    .begin_render_pass(&rp, &fb)
                    .end()
                    .finish();
                let _presented = frame
                    .submit(&commands)
                    .expect("submit")
                    .present()
                    .expect("present");
                drawn += 1;
            }
            let secs = started.elapsed().as_secs_f64();
            println!(
                "rendered {drawn} frames in {secs:.2}s = {:.1} fps",
                f64::from(drawn) / secs
            );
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
