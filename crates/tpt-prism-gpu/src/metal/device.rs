// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Metal device and command queue, bound to an `NSView` supplied by the host.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_metal::{MTLCommandQueue, MTLCreateSystemDefaultDevice, MTLDevice};
use tpt_prism_image::Format;
use tpt_prism_pipeline::RenderPass;
use tpt_prism_surface::WindowHandle;

use crate::GpuError;

/// A render pass known to the device. Only clear colours are kept for now.
pub(crate) struct RenderPassEntry {
    pub(crate) clear: [f32; 4],
}

/// A Metal device with one command queue, for one `NSView`.
pub struct MetalDevice {
    pub(crate) device: Retained<ProtocolObject<dyn MTLDevice>>,
    pub(crate) queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    /// The host's `NSView`. Not owned: the host keeps the window alive.
    pub(crate) view: *mut AnyObject,
    pub(crate) render_passes: RefCell<HashMap<u64, RenderPassEntry>>,
}

impl MetalDevice {
    /// Creates the system default Metal device for `window`.
    ///
    /// # Errors
    /// Fails if the window is not an AppKit view, no Metal device exists, or the
    /// device cannot create a command queue.
    pub fn new(window: WindowHandle) -> Result<Rc<Self>, GpuError> {
        let view = match window {
            WindowHandle::AppKit { ns_view } => ns_view as *mut AnyObject,
            _ => return Err(GpuError::Unsupported("Metal needs an AppKit view")),
        };
        let device = MTLCreateSystemDefaultDevice()
            .ok_or(GpuError::Loader("no system default Metal device".into()))?;
        let queue = device.newCommandQueue().ok_or(GpuError::Loader(
            "could not create a Metal command queue".into(),
        ))?;
        Ok(Rc::new(Self {
            device,
            queue,
            view,
            render_passes: RefCell::new(HashMap::new()),
        }))
    }

    /// The GPU's name, as reported by Metal.
    pub fn adapter_name(&self) -> String {
        self.device.name().to_string()
    }

    /// Registers a render pass with one `Bgra8Unorm` colour attachment and no depth.
    ///
    /// # Errors
    /// Fails for other attachment counts, formats or depth attachments.
    pub fn register_render_pass(&self, pass: &RenderPass<'_>) -> Result<(), GpuError> {
        if self.render_passes.borrow().contains_key(&pass.id()) {
            return Ok(());
        }
        let desc = pass.desc();
        let [color] = desc.color_attachments.as_slice() else {
            return Err(GpuError::Unsupported(
                "Metal passes need one colour attachment",
            ));
        };
        if color.format != Format::Bgra8Unorm || desc.depth_attachment.is_some() {
            return Err(GpuError::Unsupported(
                "Metal passes support one Bgra8Unorm colour attachment for now",
            ));
        }
        self.render_passes.borrow_mut().insert(
            pass.id(),
            RenderPassEntry {
                clear: desc.clear_color,
            },
        );
        Ok(())
    }
}
