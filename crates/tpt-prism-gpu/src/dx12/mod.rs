// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! DX12 backend (Windows). Device and memory in `device`; flip-model swapchain
//! and command recording in `swapchain`.

mod device;
mod swapchain;

pub use device::{Dx12Device, Dx12Memory};
pub use swapchain::Dx12Swapchain;
