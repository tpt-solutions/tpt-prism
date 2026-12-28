# tpt-prism

A zero-build-script, formally-contracted GPU rasterization substrate for
`tpt-nova`. Prism replaces the parts of `wgpu` the engine does not need, and
moves safety from runtime validation to type-state encoding and contracts.

Copyright (c) 2026 TPT Solutions.

## Purpose

- **Pure MIT-compatible dependency chain.** Every dependency must offer MIT or
  a permissive licence. GPL, AGPL, LGPL and MPL are denied. See
  [CONTRIBUTING.md](CONTRIBUTING.md#dependency-policy).
- **No build scripts.** There is no `build.rs`. FFI bindings are generated on a
  developer machine and committed. Shaders are compiled offline and embedded
  with `include_bytes!`.
- **No runtime shader compiler.** `naga` is not a dependency.
- **Explicit state.** Viewport, scissor, blend and depth state are bound on the
  pipeline. There is no hidden frame pacing and no automatic resizing.

## Non-goals

Prism is not a general-purpose WebGPU implementation. It does not validate
untrusted input, track browser-style error scopes, or create windows. It trusts
its caller (`tpt-nova`).

## Crates

| Crate | Role |
| --- | --- |
| `tpt-prism-contracts` | Type-state markers and the `requires!` / `ensures!` contract macros |
| `tpt-prism-surface` | Window handles, surfaces, swapchains, and the `Acquired -> Rendered -> Presented` frame lifecycle |
| `tpt-prism-pipeline` | Render passes, framebuffers, and graphics pipelines bound to a render pass by an invariant brand |
| `tpt-prism-command` | `CommandEncoder<State>` with `Idle`, `InRenderPass` and `InComputePass` |
| `tpt-prism-image` | Textures, image views with validated sub-ranges, samplers, and the interim `GpuMemory` allocator |
| `tpt-prism` | Umbrella crate that re-exports the five crates above, with a `prelude` |
| `tpt-prism-gpu` | Native backends: Vulkan (Windows, Linux), DX12 (Windows) and Metal (macOS) |

Each crate has its own README and CHANGELOG.

## Status

The backend-agnostic layers are implemented and tested. Vulkan and DX12 run on
Windows: clear, triangle, textured quad, depth-tested cube, and, through
`tpt-nova`, a lit cube with a shadow map and sprites. Vulkan also has headless
offscreen targets, readback, texture copies, two-sided stencil and colour-target
transitions, tested without a window on an NVIDIA RTX 3050. Linux code is
compile-checked only. The Metal backend compiles for macOS but has not been run.
The CI workflow is written but has not yet run on GitHub runners.
See [todo.md](todo.md) for the full plan and what remains.

## v1.0 scope

The following are in scope for v1.0:

- Vulkan, Metal and DX12 backends on Windows, Linux (X11 and Wayland) and macOS
- Surfaces and swapchains, with present modes `VSync`, `Immediate` and `Mailbox`
- Explicit render passes and framebuffers
- Graphics pipelines with vertex input, rasterization, depth/stencil (Phase 4),
  SourceOver and premultiplied alpha blending, and colour write masks
- Command recording with type-state, including draw, indexed draw, texture copy
  and transitions between passes
- Textures with mipmaps, image views, and linear clamp-to-edge samplers
- Uniform buffers for MVP matrices

## Explicitly excluded from v1.0

Taken from spec section 4. These must not be added:

- Ray tracing (acceleration structures, ray pipelines, shader binding tables)
- Mesh and task shaders
- Tessellation and geometry shaders
- Dynamic rendering (`VK_KHR_dynamic_rendering`)
- Dual-source blending and logic operations
- Multi-GPU and explicit multi-adapter use
- Formal verification of the GPU driver. Prism trusts the vendor's binary blob
  and verifies only its own API boundary.

## Building

```sh
cargo build --workspace
cargo test --workspace
scripts/check-policy.sh
```

The toolchain is pinned in [rust-toolchain.toml](rust-toolchain.toml).

## Licence

Dual-licensed under either of

- [MIT licence](LICENSE-MIT)
- [Apache licence, version 2.0](LICENSE-APACHE)

at your option.
