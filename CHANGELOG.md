# Changelog

All notable changes to tpt-prism are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

- Headless Vulkan device: `Device::new_headless` creates a device with no window or swapchain. `Device::execute` records and runs a command buffer, and `Device::read_texture` copies a colour texture back to host memory. Offscreen colour targets are readable, and Vulkan tests for them run on an NVIDIA RTX 3050.
- Texture copy between passes: `CommandEncoder::copy_texture` copies the top-left region of mip 0, layer 0 between two colour textures of the same format. Vulkan only; DX12 reports it as unsupported.
- `ImageUsage::ColorTarget` moves a texture to the colour attachment layout, so a pass can draw into a texture an earlier pass sampled.
- `CommandEncoder::draw_range` draws a run of vertices from a shared buffer (`Command::Draw` gains `first_vertex`), so many fills can share one vertex buffer.
- Two-sided stencil state with `StencilFaceState` for front and back faces, read and write masks, and `StencilOp::IncrementWrap` and `DecrementWrap`. The reference value is set per draw with `CommandEncoder::set_stencil_reference`. Vulkan only; DX12 reports the reference as unsupported.
- `BlendState::Premultiplied` for premultiplied-alpha blending, and `ColorWriteMask` on `ColorBlendState` to choose which channels a pipeline writes (Vulkan and DX12).
- `Format::Rgba32Float` (16 bytes per texel), on Vulkan and DX12. Readback accepts any colour format. Depth textures still cannot be read back.
- Resource release: `Device::release_texture`, `Device::release_buffer` and `Device::reset_bindings` on Vulkan. Releasing destroys the native object and drops framebuffers that use it.
- Offscreen depth targets on Vulkan and DX12: a render pass can write a depth texture that a later pass samples. `CommandEncoder::transition_texture` with `ImageUsage` moves a texture between the depth-target and shader-read states, and `CommandBuffer::extend` joins several passes into one submission.
- Shadow map path: a depth-only pass (`shadow` shader) into a 1024 x 1024 `Depth32Float` target, then a shader read in the lit cube shader. Verified on DX12 and Vulkan (0 validation errors) through `tpt-nova`.
- Embedded shaders for the lit cube (`lit_cube`, directional light), the shadow pass (`shadow`) and sprites (`sprite`, alpha-blended), SPIR-V and DXIL.
- Content-hash ids for render passes, framebuffers, graphics pipelines and bind groups (FNV-1a over the description). An identical description gives the same id, so a renderer can rebuild these each frame. `Framebuffer::views` returns the views bound to a framebuffer.
- `Texture::new_with_bytes` takes a minimum allocation size from the backend. Vulkan asks the driver for the size (`Device::texture_bytes`), since a 4 MB depth image needed 4.7 MB.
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
  plus the policy checks. The workflow has not yet run on GitHub runners.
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

### Changed

- Bind group ids are content hashes. They used to come from a global counter, so an identical group rebuilt each frame got a new id.
- The CI Kani proof job is removed because it took too long. Spec 2.4.3 still requires a bounded model checker in CI, so a replacement is an open decision (see `todo.md`). The Kani harnesses remain and run locally under `cargo kani`.
- Texture allocations are never smaller than the texel count, and are sized by the backend when the driver needs more.
- Textures are placed in a device-local memory block on Vulkan (`Device::texture_memory`). Buffers and readback staging stay in the host-visible block (`Device::memory`). Discrete GPUs cannot hold colour or depth images in host-visible memory, so offscreen targets failed there before. `Device::new` and `new_headless` size both blocks from one argument.
- The shaders moved to `crates/tpt-prism-gpu/shaders/compiled/`, so the compiled SPIR-V and DXIL ship in the published `tpt-prism-gpu` package.
- Breaking: `DepthStencilState::stencil` is a two-sided `StencilState` with `front` and `back` faces, not a single face.
- Set layouts are cached by their bindings, so a bind group no longer creates a new layout each time.

### Fixed

- Vulkan: the render-finished semaphore is one per swapchain image.
- Vulkan: descriptor set layouts are registered once. A double destroy at teardown caused a crash (`C0000374`).
- Vulkan: `Texture::free` and `StorageBuffer::free` released only the memory. The image or buffer stayed registered under the same key, so a reused range returned the old object, and bind groups and framebuffers could match stale resources. Release now destroys the native object.
- Vulkan: descriptor sets were never returned to the pool, so long-running frames exhausted it. `reset_bindings` returns every set.
- Vulkan: `upload_texture` left the layout at `UNDEFINED` after writing, so the next transition discarded the texels.
- Vulkan: reading back a 1 x 1 texture allocated less staging memory than the buffer requires. The allocation is now rounded to 256 bytes.
- Vulkan: a loader with no installed driver (`VK_ERROR_INCOMPATIBLE_DRIVER`) is reported as a loader error, so the headless tests skip instead of panicking.

### Known gaps

- Metal pipelines and draws are not implemented, and the Metal triangle needs offline `.metallib` shaders.
- DX12 does not support stencil state or stencil reference, texture copies, compute or mip-chain uploads.
- Linux Vulkan is compile-checked only and has not been run.
- `tpt-matrix` does not implement `GpuMemory` yet. This is deferred until compute and graphics share one device.
- No release has been published. Publishing is excluded by request.
