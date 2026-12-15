# Changelog

All notable changes to tpt-prism are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- `raw-window-handle` 0.6 integration in `tpt-prism-surface`: `Surface::from_window` accepts any window that
  provides raw handles, and `WindowHandle::from_raw` converts them. Missing `HINSTANCE` and mismatched kinds are rejected.
- Depth in swapchain render passes on Vulkan and DX12: the swapchain owns a `Depth32Float` buffer that is recreated on resize. `RenderPassDesc::clear_depth` sets the depth clear value. DX12 pipelines take depth test, write and compare state. Verified on Windows by the cube examples.
- Kani proofs (allocator non-overlap, draw recording) pass under `cargo kani` on Linux (WSL Ubuntu 24.04).
- Metal backend (macOS, `tpt-prism-gpu::metal`): `MetalDevice` (system device, command queue, host `NSView`), `MetalSwapchain` (`CAMetalLayer` on the view, drawable per frame) and clear passes. Compile-checked for `aarch64-apple-darwin`; not run on macOS. Pipelines and draws are not supported yet, and triangle needs offline `.metallib` shaders.
- Linux and macOS `cargo check` and `clippy -D warnings` pass for the whole workspace (checked locally; CI not yet run).
- Cube examples (`cube`, `dx12_cube`): depth-tested, textured, rotating cube with a 36-index mesh. `Mat4::rotation_x` added. Verified on Windows with screenshots.
- Textured-quad examples (Vulkan and DX12) load `examples/assets/checker.png` with the `png` crate (dev-dependency only).
- DX12 backend in `tpt-prism-gpu::dx12` (via the `windows` crate 0.62): adapter and device, direct queue with fence pacing, a flip-model DXGI swapchain with `FLIP_DISCARD`, upload-heap memory block, committed textures, per-pipeline root signatures with one descriptor table per set and class, shader-visible descriptor heaps for bind groups. Verified on Windows (Intel Iris Xe) with clear, triangle and textured examples. Stencil state, compute and mipmap uploads are not yet supported. Depth attachments and depth state are supported (see below).
- DX12 examples: `dx12_clear_window`, `dx12_triangle`, `dx12_textured_quad`.
- Vulkan backend in `tpt-prism-gpu` (via `ash`, runtime-loaded): device bootstrap, Win32, X11 and
  Wayland surfaces, swapchain creation and recreation, and command recording. Verified on
  Windows (Intel Iris Xe) with clear, triangle and textured-quad examples. Linux code is
  compile-checked only.
- Embedded compiled shaders (`include_bytes!`): triangle and textured-quad, SPIR-V and DXIL.
- `UniformBuffer` rounds sizes to 256 bytes; `Mat4` with a depth [0,1] perspective matrix.
- Texture staging buffers are aligned to 512 bytes.
- Swapchain `submit` step: `Frame<Acquired>::submit` produces `Frame<Rendered>`.
- Build-script allowlist (`scripts/build-script-allowlist.txt`) for `ash`, whose build script is a no-op without the `linked` feature.

- Cargo workspace with five layer crates (`tpt-prism-surface`, `-pipeline`,
  `-command`, `-image`, `-contracts`) and the `tpt-prism` umbrella crate.
- Dual licence `MIT OR Apache-2.0` with `LICENSE-MIT` and `LICENSE-APACHE`.
- `deny.toml` policy and `scripts/check-policy.sh`, which rejects `build.rs`,
  `bindgen` and `naga`, and Apache-only dependencies.
- CI workflow: build, test, clippy, fmt, and cargo-deny on Windows, Linux and macOS,
  plus the policy checks and a Kani proof job.
- Pinned Rust toolchain (`rust-toolchain.toml`, 1.97.1).
- `requires!` and `ensures!` contract macros; sealed type-state markers.
- Swapchain lifecycle `Acquired -> Rendered -> Presented` over a backend trait,
  with `HeadlessBackend` for tests. Image indices are checked against the image count.
- Render passes, framebuffers and graphics pipelines bound by an invariant brand.
- `CommandEncoder` type-state (`Idle`, `InRenderPass`, `InComputePass`) with
  draw, indexed draw, and vertex and index buffer binding.
- Textures with mip chains, image views with validated sub-ranges, and a
  linear clamp-to-edge sampler.
- `GpuMemory` trait, `HostArena` interim allocator, `StorageBuffer`, and the
  `upload` function with contracts.
- Kani proof harnesses for allocator non-overlap and draw recording.
- Depth and stencil state (depth test, depth write, compare op, stencil face) with
  stencil-format validation; `Depth24UnormStencil8` format.
- Bind groups (`BindGroupLayout`, `BindGroup`) with exact layout checking, and
  the `bind_group` command.
- `UniformBuffer` and column-major `Mat4` with a `[0, 1]` depth perspective.

### Not yet implemented

- Vulkan, Metal and DX12 platform backends and FFI bindings.
- Device and queue bootstrap.
- Shader compilation output and `include_bytes!` embedding.
