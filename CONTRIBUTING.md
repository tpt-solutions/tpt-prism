# Contributing to tpt-prism

Copyright (c) 2026 TPT Solutions.

## Ground rules

1. Read [spec.txt](spec.txt) and [todo.md](todo.md) first. The `Decisions`
   section in `todo.md` overrides the spec where they differ.
2. Every source file starts with the SPDX header:

   ```rust
   // SPDX-License-Identifier: MIT OR Apache-2.0
   // Copyright (c) 2026 TPT Solutions
   ```

3. Do not add a `build.rs`. CI fails if one exists.
4. Do not add `bindgen` or `naga` to the dependency tree. CI fails if either appears.
5. Do not add v1.0 exclusions (see [README.md](README.md#explicitly-excluded-from-v10)).

## Dependency policy

- Every dependency must offer MIT, or be permissive (BSD-2/3, ISC, Zlib,
  Unicode-3.0). A dual licence such as `MIT OR Apache-2.0` is accepted.
- Apache-2.0 alone is rejected. `cargo deny` cannot express "must offer MIT", so
  `scripts/check-policy.sh` enforces this in CI.
- GPL, AGPL, LGPL and MPL are denied in `deny.toml`.
- Run `cargo deny check` and `scripts/check-policy.sh` before adding a dependency.

## Contract style guide

Contracts are part of the API, not comments. Follow these rules:

- **Preconditions** use `requires!(cond, "message")`. They are checked in debug
  builds and compile to nothing in release.
- **Postconditions** use `ensures!(cond, "message")`, with the same rules.
- **Invalid states that the type system can express** become type-state. Do not
  add a runtime check for them. Example: `draw` exists only on
  `CommandEncoder<'_, InRenderPass>`.
- **Invalid inputs that the type system cannot express** return `Result` at
  construction. Example: `ImageView` sub-ranges. These checks run in all builds.
- **Backend output** that crosses FFI is checked in all builds. Example:
  `Swapchain::acquire_next_image` rejects out-of-range image indices.
- Write a `# Contracts` section in the rustdoc of every function that has
  `requires` or `ensures`, using the form in spec 2.4.2.

## Type-state conventions

- State markers live in `tpt-prism-contracts` and are sealed.
- Methods that change state take `self` and return the new state.
- Render passes use an invariant brand `'b`, created by `with_render_pass`.
  Pipelines, framebuffers and encoders must come from the same brand.

## Shader workflow (offline, no runtime compiler)

Shaders are written in GLSL or HLSL and compiled ahead of time. The outputs are
committed and embedded with `include_bytes!`.

| Target | Tool | Command (example) |
| --- | --- | --- |
| Vulkan (SPIR-V) | `glslangValidator` | `glslangValidator -V shaders/tri.vert -o crates/tpt-prism-gpu/shaders/compiled/tri.vert.spv` |
| DX12 (DXIL) | `dxc` | `dxc -T vs_6_0 -E main shaders/tri.hlsl -Fo crates/tpt-prism-gpu/shaders/compiled/tri.vs.dxil` |
| Metal (MSL) | Metal compiler (`xcrun metal`, `xcrun metallib`) | `xcrun metal -c shaders/tri.metal -o crates/tpt-prism-gpu/shaders/compiled/tri.air` |

Compile on a developer machine, check the output into `crates/tpt-prism-gpu/shaders/compiled/`, and
embed it:

```rust
const TRI_VERT: Shader = Shader {
    spirv: include_bytes!("../shaders/compiled/tri.vert.spv"),
    msl: include_bytes!("../shaders/compiled/tri.metallib"),
    dxil: include_bytes!("../shaders/compiled/tri.vs.dxil"),
};
```

Temporary `*.tmp` outputs of these tools are git-ignored. Compiled binaries
are not.

## FFI workflow (local bindgen, no build script)

FFI bindings are generated once on a developer machine and committed. CI never
runs `bindgen`.

1. Install `bindgen-cli` and the platform SDK headers (Vulkan SDK, Windows SDK,
   or Xcode for Metal).
2. Generate the bindings for the surface and swapchain extensions only. Keep
   the allow-list narrow.
3. Commit the generated `.rs` file under `crates/<crate>/src/ffi/`.
4. Confirm there is no `build.rs` and run `scripts/check-policy.sh`.

## Verification

- Proof harnesses use `#[cfg(kani)]` and `#[kani::proof]`. CI no longer runs them, because the job took too long. Run them with `cargo kani -p <crate>` on Linux or WSL, not on Windows.
- Compile-fail tests show that invalid type-state usage does not compile. Use
  doctests marked `compile_fail`.

## Before you open a pull request

```sh
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/check-policy.sh
```

Update the `CHANGELOG.md` of each crate you changed under `Unreleased`, and the
workspace `CHANGELOG.md` for cross-crate changes. Tick off completed items in
`todo.md`. Each crate's README is included as its crate docs, so its examples run
as doctests.
