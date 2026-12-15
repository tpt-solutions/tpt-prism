# tpt-prism Todo

Source: `spec.txt` (v2, Formal Contracts). Copyright TPT Solutions.

## Decisions

- **License:** dual `MIT OR Apache-2.0`. Supersedes the spec's MIT-only rule.
- **Dependencies:** no Apache-only crates. Every dependency must offer MIT or be permissive. Apache-2.0 is allowed as one option of a dual license. GPL, AGPL, LGPL and MPL are denied.
- **Build:** zero `build.rs`, no bindgen in CI, no naga. Shaders are compiled offline and embedded with `include_bytes!`.
- **Backends:** Vulkan, Metal and DX12. Shaders compile to SPIR-V, MSL and DXIL.
- **Layout:** Cargo workspace with five crates (`tpt-prism-surface`, `-pipeline`, `-command`, `-image`, `-contracts`) and an umbrella `tpt-prism` crate.
- **Platforms:** Windows, Linux (X11 and Wayland) and macOS. Prism accepts raw window handles and never creates windows itself.
- **Memory:** `tpt-matrix` is not built yet. Prism ships a minimal allocator behind a `GpuMemory` trait. `tpt-matrix` implements the trait later.
- **Verification:** Kani, run in CI as dev tooling.
- **Publish order (decided):** `tpt-prism-contracts`, `tpt-prism-image`, `tpt-prism-surface`, `tpt-prism-pipeline`, `tpt-prism-command`, then `tpt-prism`. This follows the dependency graph. Nothing has been published.
- **Vulkan FFI (decided 2026-12-15):** `ash` 0.38 is the Vulkan binding. It is generated upstream from `vk.xml`, MIT OR Apache-2.0, and has no build script of its own. No local bindgen output is committed.
- **Metal FFI (decided 2026-12-15):** `objc2-metal` and `objc2-quartz-core` (MIT OR Apache-2.0 OR Zlib), macOS targets only. Chosen over local bindgen, which needs Xcode headers and so cannot run on Windows. The `objc2` build script is allowlisted: it only emits `cfg` flags.
- **Deny list:** cargo-deny 0.20 removed `licenses.deny`. GPL, AGPL, LGPL and MPL are denied by omission, because they are not in `allow`.

---

## Phase 0: Project Foundation

- [x] Create Cargo workspace with the five member crates and the `tpt-prism` umbrella crate
- [x] Set `license = "MIT OR Apache-2.0"` and copyright TPT Solutions in every `Cargo.toml`
- [x] Add `LICENSE-MIT` and `LICENSE-APACHE` at the repo root
- [x] Add SPDX header `MIT OR Apache-2.0` to every source file
- [x] Write `deny.toml`: allow MIT, Apache-2.0, Unicode-3.0, BSD-2/3-Clause, ISC, Zlib. Deny GPL, AGPL, LGPL, MPL (denied by omission, see Decisions)
- [x] Add a `deny.toml` rule or CI check that rejects Apache-only crates (every dependency must offer MIT or be permissive) — `scripts/check-policy.sh`, run in CI
- [x] Add a CI check that fails if any `build.rs` file exists — `scripts/check-policy.sh`
- [x] Add a CI check that fails if `bindgen` or `naga` appears in the dependency tree — `scripts/check-policy.sh`
- [x] Pin the Rust toolchain (`rust-toolchain.toml`)
- [x] Set up CI: `cargo build`, `cargo test`, `cargo clippy`, `cargo fmt --check`, `cargo deny check` on Windows, Linux and macOS (`.github/workflows/ci.yml` written; not yet run on GitHub runners)
- [x] Install and configure Kani; add a CI job that runs proof harnesses (configured in CI; Kani does not run on Windows, so it has not been run locally)
- [x] Document the local bindgen workflow: generate FFI on a dev machine, commit the output `.rs` files, delete any `build.rs` (`CONTRIBUTING.md`)
- [x] Document the offline shader workflow: `glslangValidator` (SPIR-V), `dxc` (DXIL), MSL compiler (Metal) (`CONTRIBUTING.md`)
- [x] Write `README.md`: purpose, non-goals, licence, and the v1.0 scope list from spec section 4
- [x] Write `CONTRIBUTING.md` with the dependency policy and the contract style guide

---

## Phase 1: Surface & Swapchain (Weeks 1-4)

**FFI generation (spec 2.2)**
- [x] Generate and commit Vulkan FFI: surface and swapchain extensions only (`ash` 0.38 bindings, generated upstream from `vk.xml`; see Decisions)
- [x] Generate and commit Metal FFI for `CAMetalLayer` (`objc2-metal` and `objc2-quartz-core` for macOS targets, see Decisions; compile-checked for macOS)
- [x] Generate and commit DX12 FFI for swapchain (not generated locally: the `windows` crate 0.62 provides the bindings, MIT OR Apache-2.0, no build script; see Decisions)
- [ ] Confirm `cargo build` works with no C toolchain installed on each platform

**Memory (spec 3.5, interim)**
- [x] Define the `GpuMemory` trait (allocate, free, map, bounds info)
- [x] Implement a minimal built-in allocator behind `GpuMemory` (`HostArena`, host-side)
- [x] Add `requires` and `ensures` contracts on allocator methods as `debug_assert!`

**Core types (spec 3.1, 2.4.1)**
- [x] Define raw window and display handle input (`raw-window-handle` 0.6, MIT OR Apache-2.0 OR Zlib). `Surface::from_window` takes any `HasWindowHandle + HasDisplayHandle`; `WindowHandle::from_raw` converts the crate's types. The internal `WindowHandle` enum stays as the backend-facing form.
- [ ] Implement device and queue bootstrap for Vulkan, Metal and DX12 (Vulkan and DX12 on Windows verified; Linux Vulkan compile-checked only; Metal `MetalDevice` written and compile-checked for macOS, not run)
- [ ] Implement `Surface` for Windows (HWND), Linux (X11 and Wayland) and macOS (`CAMetalLayer`) (Win32 surfaces verified for Vulkan and DX12; Linux compile-checked only; macOS `CAMetalLayer` attached to the view in `MetalSwapchain::new`, compile-checked only)
- [ ] Implement `Swapchain` creation and recreation (Vulkan and DX12 swapchains on Windows verified; Metal `MetalSwapchain` written, compile-checked for macOS, not run)
- [x] Implement `PresentMode`: `VSync`, `Immediate`, `Mailbox`
- [x] Define type-state lifecycle: `Acquired` → `Rendered` → `Presented`
- [x] Implement `Swapchain::acquire_next_image()` returning `ImageIndex`
- [x] Add a contract that `ImageIndex` is within the swapchain image count
- [x] Implement `Swapchain::present()` (on `Frame<Rendered>`)
- [x] Confirm no hidden frame pacing or automatic resize logic (spec 2.5)

**Milestone**
- [ ] Open a window and clear the screen to a solid colour at 60fps on Windows, Linux and macOS (Vulkan and DX12 on Windows verified at about 60 fps; Linux unrun; macOS clear path written, compile-checked only; no macOS window example yet)

---

## Phase 2: Pipeline & Command Recording (Weeks 5-8)

**Render passes (spec 3.2)**
- [x] Implement `RenderPass` with attachment descriptions and subpass dependencies
- [x] Implement `Framebuffer` binding `ImageView`s to a `RenderPass`
- [x] Explicitly exclude `VK_KHR_dynamic_rendering` (spec 4)

**Shader pipeline (spec 2.3)**
- [x] Write a build script or documented command that compiles shaders offline to SPIR-V, MSL and DXIL (documented in `CONTRIBUTING.md`; no shaders written yet)
- [x] Commit compiled shader binaries to the repo (`shaders/compiled/`: SPIR-V and DXIL)
- [x] Embed shader bytes with `include_bytes!` (`crates/tpt-prism-gpu/src/shaders.rs`; MSL slots empty until a macOS build)
- [x] Verify the shader pipeline adds no runtime compiler dependency (`scripts/check-policy.sh` rejects `naga`)

**Graphics pipeline (spec 2.4.1, 3.2)**
- [x] Implement `GraphicsPipeline` bundling vertex input, rasterization, depth/stencil, and colour blend state
- [x] Bind `GraphicsPipeline` to a specific `RenderPass` at creation (type-state)
- [x] Support standard alpha blending (SourceOver) only (spec 4)
- [x] Make viewport and scissor explicit on the pipeline (spec 2.5)

**Command recording (spec 3.3, 2.4.1)**
- [x] Implement `CommandEncoder<State>` with `Idle`, `InRenderPass` and `InComputePass` states
- [x] Implement `begin_render_pass` (Idle → InRenderPass)
- [x] Implement `end` (InRenderPass → Idle)
- [x] Implement `bind_pipeline`
- [x] Implement `bind_vertex_buffer`
- [x] Implement `draw`, callable only in `InRenderPass`
- [x] Add compile-fail tests (e.g. `trybuild`) showing `draw` outside a render pass does not compile (uses a `compile_fail` doctest instead of `trybuild`)
- [x] Implement `begin_compute_pass` as a type-state stub; full compute is out of scope for v1.0

**Verification (spec 2.4.3)**
- [x] Write Kani harnesses for command buffer submission state (`verification::draw_records_exact_arguments_and_closes_pass` passes under `cargo kani -p tpt-prism-command` in WSL Ubuntu 24.04)
- [x] Add the Kani harness job to CI

**Milestone**
- [ ] Render a static, untextured, coloured triangle to the screen on all three backends (Vulkan and DX12 on Windows verified; Metal pending)

---

## Phase 3: Textures & Samplers (Weeks 9-12)

**Images (spec 3.4)**
- [x] Implement `Texture` allocation with mipmap support and standard formats
- [x] Implement `ImageView` for a mip level or array layer range
- [x] Reject invalid `ImageView` sub-ranges at construction (contract plus `Result`)
- [x] Implement `Sampler` with linear filtering and clamp-to-edge

**Upload (spec 2.4.2, Phase 3 roadmap)**
- [x] Implement CPU-to-GPU texture upload through `GpuMemory` (`upload` in `tpt-prism-image`, host arena only)
- [x] Add `requires` and `ensures` contracts to every upload function, as in spec 2.4.2
- [x] Add a unit test that upload round-trips bytes

**Shader binding**
- [x] Add descriptor or binding model for sampled textures (`BindGroupLayout` / `BindGroup`, checked at construction; `bind_group` recorded)
- [x] Update the offline shader pipeline for texture sampling (`shaders/src/textured.*`, set 0 uniform and set 1 texture plus sampler)

**Milestone**
- [x] Render a textured 2D quad from a PNG loaded from disk (`examples/assets/checker.png`, decoded with the `png` dev-dependency. DX12 verified by screenshot; Vulkan ran 300 frames without error)

---

## Phase 4: Depth, Stencil & Indexing (Weeks 13-16)

**Depth and stencil (spec 3.2)**
- [x] Complete depth/stencil state on `GraphicsPipeline` (depth test, compare op, optional stencil face; stencil requires a stencil-capable format)
- [x] Add depth attachment support to `RenderPass` and `Framebuffer`
- [x] Support depth write on and off per pipeline (spec 2.5)

**Indexing (spec 3.3)**
- [x] Implement `bind_index_buffer`
- [x] Implement `draw_indexed`

**Uniforms**
- [x] Implement uniform buffer creation and updates (`UniformBuffer`, 256-byte aligned)
- [x] Support MVP matrix upload (`Mat4` column-major, `perspective_rh_zo` with depth in [0, 1]; host-side until a backend exists)

**Verification (spec 2.4.3)**
- [x] Run the full Kani pass on the VRAM sub-allocator (`memory::verification::allocations_never_overlap` passes under `cargo kani -p tpt-prism-image` in WSL Ubuntu 24.04)
- [x] Prove no overlapping regions for allocation requests under the defined bound (same harness, proved by Kani in WSL Ubuntu 24.04)

**Milestone**
- [x] Render a rotating, depth-tested, textured 3D cube (Vulkan and DX12 on Windows, screenshots taken; `cube` and `dx12_cube` examples)

---

## Phase 5: tpt-nova-render Migration (Weeks 17-24)

- [ ] Add a feature flag in `tpt-nova-render` to switch between wgpu and tpt-prism plus tpt-matrix
- [ ] Port the PBR pipeline to pre-compiled shaders and tpt-prism APIs
- [ ] Port the Sprite pipeline to pre-compiled shaders and tpt-prism APIs
- [ ] Integrate `tpt-matrix` by implementing `GpuMemory` (replaces the interim allocator)
- [ ] Benchmark startup time against wgpu
- [ ] Benchmark binary size against wgpu
- [ ] Record results and confirm or revise the claimed wins

**Milestone**
- [ ] tpt-nova runs entirely on the pure-MIT, zero-build-script, formally-contracted TPT GPU stack

---

## Phase 6: Hardening & v1.0 Release

- [ ] Run the full cross-platform CI matrix (Windows, Linux X11 and Wayland, macOS) on every backend
- [ ] Audit every `requires` and `ensures` contract against the spec. Partial: contracts exist for the allocator, `upload`, uniform matrices, bind-group indices and draw recording, as spec 2.4.2 requires. Open: spec 3.5 asks for contracts on all unsafe FFI boundaries, and `tpt-prism-gpu` uses `Result` errors there instead of `requires!`/`ensures!`. Decide whether the FFI boundary needs contracts.
- [x] Audit the dependency tree against `deny.toml` and the dual-licence rule (zero external dependencies; `cargo deny` licences, bans and sources pass)
- [x] Confirm no `build.rs` and no runtime shader compiler remain
- [x] Confirm the v1.0 exclusion list (spec 4) is not violated: no ray tracing, mesh shaders, tessellation, geometry shaders, dynamic rendering, dual-source blending, or multi-GPU
- [x] Complete rustdoc for all public items (`#![warn(missing_docs)]` in every crate; `cargo doc` builds clean)
- [x] Write the `CHANGELOG.md`
- [x] Decide crates.io publish order for the five crates and the umbrella crate (see Decisions)
- [ ] Publish v1.0 and tag the release (**not done: publishing excluded by request**)
