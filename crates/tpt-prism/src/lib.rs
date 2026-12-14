// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! tpt-prism: a zero-build-script, formally-contracted GPU rasterization substrate.
//!
//! This umbrella crate re-exports the five layer crates. Safety comes from
//! type-state encoding and contracts, not from runtime validation (spec 2.4).
//!
//! Status: the backend-agnostic layers are implemented and tested. The Vulkan,
//! Metal and DX12 platform backends are not written yet.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub use tpt_prism_command as command;
pub use tpt_prism_contracts as contracts;
pub use tpt_prism_image as image;
pub use tpt_prism_pipeline as pipeline;
pub use tpt_prism_surface as surface;

/// Common imports for engine code.
pub mod prelude {
    pub use tpt_prism_command::{Command, CommandEncoder, IndexType};
    pub use tpt_prism_image::memory::{GpuMemory, HostArena, StorageBuffer};
    pub use tpt_prism_image::uniform::{Mat4, UniformBuffer};
    pub use tpt_prism_image::{Format, ImageView, Sampler, Texture, TextureDesc};
    pub use tpt_prism_pipeline::bindings::{
        BindGroup, BindGroupLayout, BindingEntry, BindingResource, BindingType,
    };
    pub use tpt_prism_pipeline::{
        with_render_pass, CompareOp, DepthStencilState, GraphicsPipelineDesc, RenderPassDesc,
    };
    pub use tpt_prism_surface::{PresentMode, Surface, Swapchain, SwapchainDesc, WindowHandle};
}
