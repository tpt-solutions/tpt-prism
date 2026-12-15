// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Metal swapchain: a `CAMetalLayer` attached to the host's view. Each frame
//! takes one drawable, renders into it, and presents it in `submit`.

use std::rc::Rc;

use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_foundation::NSSize;
use objc2_metal::{
    MTLClearColor, MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLDrawable,
    MTLLoadAction, MTLPixelFormat, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLStoreAction,
};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use tpt_prism_command::{Command, CommandBuffer};
use tpt_prism_surface::{PresentMode, SurfaceError, SwapchainBackend, SwapchainDesc};

use super::device::MetalDevice;
use crate::GpuError;

/// A Metal swapchain. Implements [`SwapchainBackend`].
pub struct MetalSwapchain {
    device: Rc<MetalDevice>,
    layer: Retained<CAMetalLayer>,
    desc: SwapchainDesc,
    /// The drawable taken by the last `acquire_next_image`.
    current: Option<Retained<ProtocolObject<dyn CAMetalDrawable>>>,
}

fn backend(what: &'static str) -> SurfaceError {
    SurfaceError::Backend(what)
}

/// Configures `layer` for `desc` and attaches it to the device's view.
fn configure(device: &MetalDevice, layer: &CAMetalLayer, desc: &SwapchainDesc) {
    layer.setDevice(Some(&device.device));
    layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
    layer.setFramebufferOnly(true);
    layer.setDrawableSize(NSSize::new(f64::from(desc.width), f64::from(desc.height)));
    layer.setDisplaySyncEnabled(matches!(desc.present_mode, PresentMode::VSync));
}

impl MetalSwapchain {
    /// Creates a `CAMetalLayer` on the device's view.
    ///
    /// # Errors
    /// Fails if the view rejects the layer.
    pub fn new(device: Rc<MetalDevice>, desc: SwapchainDesc) -> Result<Self, GpuError> {
        let layer = CAMetalLayer::new();
        configure(&device, &layer, &desc);
        // SAFETY: `view` is the host's live NSView, and the layer is an object
        // that NSView accepts for `setLayer:`.
        unsafe {
            let view: &AnyObject = &*device.view;
            let _: () = msg_send![view, setWantsLayer: true];
            let _: () = msg_send![view, setLayer: &*layer];
        }
        Ok(Self {
            device,
            layer,
            desc,
            current: None,
        })
    }
}

impl SwapchainBackend for MetalSwapchain {
    fn image_count(&self) -> u32 {
        // Metal manages the drawable pool itself. Prism exposes one image at a time.
        1
    }

    fn acquire_next_image(&mut self) -> Result<u32, SurfaceError> {
        let drawable = self
            .layer
            .nextDrawable()
            .ok_or(backend("CAMetalLayer returned no drawable"))?;
        self.current = Some(drawable);
        Ok(0)
    }

    fn submit(&mut self, index: u32, commands: &CommandBuffer) -> Result<(), SurfaceError> {
        if index != 0 {
            return Err(backend("Metal swapchain has one image"));
        }
        let drawable = self
            .current
            .clone()
            .ok_or(backend("submit before acquire"))?;
        let texture = drawable.texture();
        let queue: &ProtocolObject<dyn MTLCommandQueue> = &self.device.queue;
        let cb = queue
            .commandBuffer()
            .ok_or(backend("could not create a command buffer"))?;

        let mut encoder: Option<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> = None;
        for command in commands.commands() {
            match *command {
                Command::BeginRenderPass { render_pass, .. } => {
                    let clear = self
                        .device
                        .render_passes
                        .borrow()
                        .get(&render_pass)
                        .ok_or(backend("render pass not registered"))?
                        .clear;
                    let desc = MTLRenderPassDescriptor::renderPassDescriptor();
                    let attachment = unsafe { desc.colorAttachments().objectAtIndexedSubscript(0) };
                    attachment.setTexture(Some(&texture));
                    attachment.setLoadAction(MTLLoadAction::Clear);
                    attachment.setStoreAction(MTLStoreAction::Store);
                    attachment.setClearColor(MTLClearColor {
                        red: f64::from(clear[0]),
                        green: f64::from(clear[1]),
                        blue: f64::from(clear[2]),
                        alpha: f64::from(clear[3]),
                    });
                    encoder = Some(
                        cb.renderCommandEncoderWithDescriptor(&desc)
                            .ok_or(backend("could not create a render encoder"))?,
                    );
                }
                Command::EndRenderPass => {
                    let enc = encoder.take().ok_or(backend("end without begin"))?;
                    enc.endEncoding();
                }
                _ => {
                    return Err(backend(
                        "Metal supports only clear passes so far (no pipelines or draws yet)",
                    ))
                }
            }
        }
        let drawable_ref: &ProtocolObject<dyn MTLDrawable> = ProtocolObject::from_ref(&*drawable);
        cb.presentDrawable(drawable_ref);
        cb.commit();
        self.current = None;
        Ok(())
    }

    fn present(&mut self, index: u32) -> Result<(), SurfaceError> {
        // `submit` already presented the drawable.
        if index == 0 {
            Ok(())
        } else {
            Err(backend("Metal swapchain has one image"))
        }
    }

    fn recreate(&mut self, desc: &SwapchainDesc) -> Result<(), SurfaceError> {
        configure(&self.device, &self.layer, desc);
        self.desc = *desc;
        Ok(())
    }
}
