# Changelog

All notable changes to tpt-prism are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [Unreleased]

### Added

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

### Not yet implemented

- Vulkan, Metal and DX12 platform backends and FFI bindings.
- Device and queue bootstrap.
- Shader compilation output and `include_bytes!` embedding.
