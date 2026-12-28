# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- Vulkan backend (`ash` 0.38, loaded at run time): device, Win32 surface, swapchain, command recording. Win32 verified on Windows. Linux compile-checked.
- DX12 backend (`windows` 0.62): device, memory, pipelines, bind groups, flip-model swapchain. Verified on Windows.
- Depth attachments (`Depth32Float`) in swapchain passes on Vulkan and DX12, with a swapchain-owned depth buffer.
- Offscreen depth targets and texture state tracking on Vulkan and DX12, so a depth pass can feed a later shader read (shadow map). Verified through `tpt-nova`.
- Metal backend for macOS (`objc2-metal` 0.3): device, `CAMetalLayer` swapchain, clear passes. Compile-checked for macOS, not run.
- Embedded compiled shaders (`include_bytes!`): triangle, textured quad, cube, lit cube, shadow (depth only) and sprite.
- Examples: clear, triangle, textured quad (PNG), cube, for Vulkan and DX12.
- Vulkan headless device: `Device::new_headless` (no window or swapchain), `Device::execute` to run a `CommandBuffer`, and `Device::read_texture` to read a colour texture back. Offscreen colour targets can be render targets and readback sources.
- Vulkan `copy_texture` between two colour textures of the same format, with each texture's layout restored afterwards. DX12 reports it as unsupported.
- Colour-target transitions (`ImageUsage::ColorTarget`) and first-vertex draws (`draw_range`) on Vulkan and DX12.
- Vulkan two-sided stencil state with wrap ops, a dynamic stencil reference, and separate read and write masks. Depth-stencil attachments load and store stencil. DX12 reports stencil reference as unsupported.
- Vulkan premultiplied-alpha blending and colour write masks. DX12 supports both.
- `Format::Rgba32Float` on Vulkan (`R32G32B32A32_SFLOAT`) and DX12 (`R32G32B32A32_FLOAT`). Readback accepts any colour format.
- Vulkan `Device::release_texture`, `Device::release_buffer` and `Device::reset_bindings`, which destroy native objects, drop framebuffers that use them, and return descriptor sets to the pool.
- Headless Vulkan tests in `tests/` (offscreen targets, readback, copy, float format, stencil, release). They skip on machines without a Vulkan driver.

### Changed

- Examples use `raw-window-handle` input through `WindowHandle`.
- Texture allocations use the backend's size requirement (`texture_bytes`) when it is larger than the texel count.
- Render passes, framebuffers, pipelines and bind groups are registered under content-hash ids, and each backend skips registration for an id it already holds.
- Vulkan textures are placed in a device-local memory block (`Device::texture_memory`), and buffers and readback staging stay in the host-visible block (`Device::memory`). `Device::new` and `new_headless` size both from one argument. Discrete GPUs cannot hold images in host-visible memory.
- Vulkan set layouts are cached by their bindings, so a bind group no longer creates a new layout.
- Compiled shaders moved to `crates/tpt-prism-gpu/shaders/compiled/`, so the SPIR-V and DXIL binaries ship inside the published package.

### Fixed

- Vulkan: one render-finished semaphore per swapchain image.
- Vulkan: descriptor set layouts are registered once, which removes a double destroy at teardown.
- Vulkan: a released texture or buffer no longer returns its old object when its range is reused. The native object is destroyed on release.
- Vulkan: descriptor sets return to the pool on `reset_bindings`, so long runs no longer exhaust it.
- Vulkan: `upload_texture` records the layout it leaves the image in, so the next transition keeps the texels.
- Vulkan: reading back a 1 x 1 texture rounds the staging allocation up to 256 bytes.
- Vulkan: a loader without an installed driver (`VK_ERROR_INCOMPATIBLE_DRIVER`) is reported as a loader error, so headless tests skip.

### Known gaps

- DX12 does not support stencil state or reference, texture copy, compute or mip-chain uploads.
- Depth textures cannot be read back.
