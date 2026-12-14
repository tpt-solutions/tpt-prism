// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Vulkan backend. Device and memory in `device`; swapchain and command
//! execution in `swapchain`.

mod device;
mod swapchain;

pub use device::{Device, VulkanMemory};
pub use swapchain::VulkanSwapchain;
