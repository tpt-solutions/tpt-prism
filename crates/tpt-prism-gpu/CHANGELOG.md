# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- Vulkan backend (`ash` 0.38, loaded at run time): device, Win32 surface, swapchain, command recording. Win32 verified on Windows. Linux compile-checked.
- DX12 backend (`windows` 0.62): device, memory, pipelines, bind groups, flip-model swapchain. Verified on Windows.
- Depth attachments (`Depth32Float`) in swapchain passes on Vulkan and DX12, with a swapchain-owned depth buffer.
- Metal backend for macOS (`objc2-metal` 0.3): device, `CAMetalLayer` swapchain, clear passes. Compile-checked for macOS, not run.
- Embedded compiled shaders (`include_bytes!`): triangle, textured quad and cube.
- Examples: clear, triangle, textured quad (PNG), cube, for Vulkan and DX12.

### Changed

- Examples use `raw-window-handle` input through `WindowHandle`.
