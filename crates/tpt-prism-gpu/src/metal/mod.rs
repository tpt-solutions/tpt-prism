// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Metal backend (macOS): device, `CAMetalLayer` swapchain and clear passes.
//!
//! Status: compile-checked for `aarch64-apple-darwin` only. It has not been run
//! on macOS. Triangle and textured passes need offline-compiled `.metallib`
//! shaders, which require Xcode's `xcrun metal` and are not built yet.

mod device;
mod swapchain;

pub use device::MetalDevice;
pub use swapchain::MetalSwapchain;
