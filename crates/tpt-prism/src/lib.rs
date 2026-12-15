// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

#![doc = include_str!("../README.md")]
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
