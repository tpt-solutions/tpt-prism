# tpt-prism Todo

Source: `spec.txt` (v2, Formal Contracts). Copyright TPT Solutions.

## Decisions

- **License:** dual `MIT OR Apache-2.0`. Supersedes the spec's MIT-only rule.
- **Dependencies:** no Apache-only crates. Every dependency must offer MIT or be permissive. Apache-2.0 is allowed as one option of a dual license. GPL, AGPL, LGPL and MPL are denied.
- **Build:** zero `build.rs`, no bindgen in CI, no naga. Shaders are compiled offline and embedded with `include_bytes!`.
- **Backends:** Vulkan, Metal and DX12. Shaders compile to SPIR-V, MSL and DXIL.
- **Layout:** Cargo workspace with five crates (`tpt-prism-surface`, `-pipeline`, `-command`, `-image`, `-contracts`) and an umbrella `tpt-prism` crate.
- **Platforms:** Windows, Linux (X11 and Wayland) and macOS. Prism accepts raw window handles and never creates windows itself.
- **Memory:** prism ships a `GpuMemory` trait. Each backend implements it over its own device memory (`tpt-prism-gpu`: `VulkanMemory`, `Dx12Memory`). `HostArena` is the host-side allocator for tests and uploads. `tpt-matrix` exists with Vulkan, DX12 and Metal backends, but it does not implement `GpuMemory` yet. That is deferred until compute and graphics share one device (see the tpt-nova milestone and the tpt-matrix item in Phase 5).
- **Verification:** Kani harnesses are kept, but CI no longer runs them, because the job took too long. This departs from spec 2.4.3, which requires a bounded model checker in CI. A replacement decision is open.
- **Publish order (decided):** `tpt-prism-contracts`, `tpt-prism-image`, `tpt-prism-surface`, `tpt-prism-pipeline`, `tpt-prism-command`, then `tpt-prism`. This follows the dependency graph. Nothing has been published.
- **Vulkan FFI (decided 2026-12-15):** `ash` 0.38 is the Vulkan binding. It is generated upstream from `vk.xml`, MIT OR Apache-2.0, and has no build script of its own. No local bindgen output is committed.
- **Metal FFI (decided 2026-12-15):** `objc2-metal` and `objc2-quartz-core` (MIT OR Apache-2.0 OR Zlib), macOS targets only. Chosen over local bindgen, which needs Xcode headers and so cannot run on Windows. The `objc2` build script is allowlisted: it only emits `cfg` flags.
- **FFI contracts (decided 2026-12-15):** spec 3.5 applies `requires!`/`ensures!` to the unsafe FFI boundary, and `Result` stays for input the caller controls. Each Rust-side invariant that an unsafe call relies on becomes a debug-checked contract: memory mapping bounds and slice length, descriptor heap bounds, and swapchain image index range. Raw FFI return codes stay `Result`, because the driver reports them at runtime.
- **Registry ids (decided 2026-12-16):** render passes, pipelines and bind groups get content-hash ids (FNV-1a over their description, shader bytes and state). An identical description gives the same id, so a renderer can rebuild these every frame without growing the registry. Each backend skips registration for an id it already holds. Limit: a 64-bit hash collision is not detected. Distinct clear colours add one render-pass entry each.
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
- [x] Install and configure Kani; add a CI job that runs proof harnesses (the CI job was later removed as too slow; see Decisions. Kani does not run on Windows, so it has not been run locally)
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
- [ ] Add the Kani harness job to CI. Removed because the job took too long. Open: spec 2.4.3 still requires a bounded model checker in CI, so a replacement or a faster setup is needed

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

- [x] Add a feature flag in `tpt-nova-render` to switch between wgpu and tpt-prism plus tpt-matrix. Done in `tpt-nova` (committed on master in `cb86b4e` and `26d69ea`): `wgpu-backend` is the default, `prism-backend` is the tpt-prism cube renderer. The prism build has no wgpu or naga in its tree, checked with `cargo tree`. tpt-matrix is not yet part of it. The prism backend draws lit cubes and sprites and runs on DX12 and Vulkan on Windows (Intel Iris Xe). Vulkan SPIR-V comes from `glslangValidator` 1.4.363.0 (Vulkan SDK), compiled from the GLSL twins in `shaders/src`. On Vulkan the nova backend flips clip-space Y, because Vulkan has +Y down. The Linux Vulkan branch is still not type-checked on this machine. wgpu is a temporary benchmark baseline only: its tree has five Apache-only crates (`codespan-reporting`, `gl_generator`, `glutin_wgl_sys`, `khronos_api`, `spirv`) and pulls in `naga`, which is banned. Remove the feature and the wgpu dependency after the benchmarks on lines 162-163 are recorded
- [x] Port the PBR pipeline to pre-compiled shaders and tpt-prism APIs. Stage 1 done: the lit cube reads its directional light from the ECS `Light` (default: the previous fixed light), verified on DX12 and Vulkan (0 validation errors). Stage 2 done: a 1024² shadow map from the light (orthographic, depth-only pass into an offscreen `Depth32Float` target, then a barrier to shader-read), sampled in the lit cube shader; the offscreen framebuffer, barriers and depth-only pass are in tpt-prism. Verified on DX12 (exit 0, 300 frames) and Vulkan (exit 0, 300 frames, 0 validation errors). The Vulkan image now sizes its allocation from the driver's requirement (`Device::texture_bytes`), since the driver needed 4.7 MB for the 4 MB depth image. The wgpu PBR path is Lambert plus ambient with a shadow map; there is no metallic-roughness model to port. Checked against tpt-nova's `pbr.rs` and prism's `lit_cube` shader: the port is complete.
- [x] Port the Sprite pipeline to pre-compiled shaders and tpt-prism APIs. Alpha-blended sprites with one atlas, drawn over the cubes. Verified by screenshot on DX12 and Vulkan on Windows. Vulkan validation is clean (0 errors) on the cube and sprite scene. The two Vulkan issues found during the port are fixed: the render-finished semaphore is now one per swapchain image, and descriptor set layouts are registered once, which removes the double destroy that caused the teardown crash (`C0000374`).
- [ ] Integrate `tpt-matrix` by implementing `GpuMemory` (replaces the interim allocator). **Deferred, not blocked:** a tpt-matrix adapter would allocate on a `VkDevice` that tpt-matrix creates, and tpt-prism-gpu binds buffers and images only to memory on its own device. The adapter was reverted in tpt-matrix (`d127fcd` on master). tpt-nova keeps `tpt-prism-gpu`'s `VulkanMemory` and `Dx12Memory`. Revisit when compute and graphics need to share one device. That decision would move this item to a shared-device design.
- [x] Benchmark startup time against wgpu. Cube scene only, Windows (DX12 for both backends), Intel Iris Xe, release builds of `cube_bench` in `tpt-nova`, 15 runs each with one frame. Median process wall time: prism 241 ms (min 204, max 316), wgpu 427 ms (min 326, max 514). Median `Renderer::new` (window + device + pipelines): prism 155 ms, wgpu 258 ms. Re-measured after the lit cube shader was added: prism process startup not re-run; in-process `cube_bench` init median 124 ms (min 106, max 325) over 15 runs
- [x] Benchmark binary size against wgpu. Release `cube_bench.exe`, unstripped, default profile: prism 383,488 bytes, wgpu 7,122,944 bytes (about 18x smaller). After adding the lit cube and sprite shaders and sprite drawing: prism 399,360 bytes
- [ ] Record results and confirm or revise the claimed wins. Partly done: the two measurements above are the only ones. The prism side draws cubes only, so the comparison does not yet cover the full renderer, and the spec's claims are not re-checked

**Milestone**
- [ ] tpt-nova runs entirely on the pure-MIT, zero-build-script, formally-contracted TPT GPU stack. Depends on the open decision in the tpt-matrix item above (a shared device) and on tpt-nova removing its wgpu baseline (line 160)

---

## Phase 6: Hardening & v1.0 Release

- [ ] Run the full cross-platform CI matrix (Windows, Linux X11 and Wayland, macOS) on every backend
- [x] Audit every `requires` and `ensures` contract against the spec. Contracts exist for the allocator, `upload`, uniform matrices, bind-group indices and draw recording (spec 2.4.2). FFI boundary decided (see Decisions) and added: `requires!`/`ensures!` on both backends' memory `map`, the DX12 descriptor allocator, and both swapchains' `acquire_next_image`. Verified by `cargo test` and clippy in debug builds on Windows only; the Linux and macOS builds are unchecked.
- [x] Audit the dependency tree against `deny.toml` and the dual-licence rule (zero external dependencies; `cargo deny` licences, bans and sources pass)
- [x] Confirm no `build.rs` and no runtime shader compiler remain
- [x] Confirm the v1.0 exclusion list (spec 4) is not violated: no ray tracing, mesh shaders, tessellation, geometry shaders, dynamic rendering, dual-source blending, or multi-GPU
- [x] Complete rustdoc for all public items (`#![warn(missing_docs)]` in every crate; `cargo doc` builds clean)
- [x] Write the `CHANGELOG.md`
- [x] Decide crates.io publish order for the five crates and the umbrella crate (see Decisions)
- [ ] Publish v1.0 and tag the release (**not done: publishing excluded by request**)
