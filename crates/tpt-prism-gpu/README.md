# tpt-prism-gpu

Native GPU backends for [tpt-prism](https://github.com/tpt-solutions/tpt-prism): Vulkan,
DX12 and Metal device bootstrap, swapchains and command execution.

Each backend turns the backend-agnostic layers into native objects. Commands refer to
resources by the ids the backend assigned when they were registered, so register a resource
before recording a command that uses it.

## Backends

| Backend | Module | Platforms | Status |
| --- | --- | --- | --- |
| Vulkan (`ash` 0.38, loaded at run time) | `vulkan` | Windows (Win32); Linux (X11, Wayland) | Win32 verified on Windows: clear, triangle, textured quad, cube. Lit cube, shadow map and sprites verified through `tpt-nova`. Headless offscreen targets, readback, texture copy and two-sided stencil tested on an NVIDIA RTX 3050. Linux compile-checked only. |
| DX12 (`windows` 0.62) | `dx12` | Windows | Verified on Windows: clear, triangle, textured quad, cube. Lit cube with shadow map verified through `tpt-nova`. Stencil state, stencil reference, texture copy, and mip-chain uploads not supported. |
| Metal (`objc2-metal` 0.3) | `metal` | macOS | Device, `CAMetalLayer` swapchain and clear passes compile for macOS. Not run yet. Pipelines and draws not supported. |

Vulkan and DX12 support depth attachments (`Depth32Float`) in swapchain passes. The
swapchain owns the depth buffer and recreates it on resize. They also support offscreen
depth targets that a later pass samples, such as a shadow map. A texture moves between the
depth-target, colour-target and shader-read states with `CommandEncoder::transition_texture`,
which records the Vulkan barrier or the DX12 resource transition.

### Headless Vulkan

`Device::new_headless` creates a Vulkan device with no window or swapchain, for offscreen
rendering. `Device::execute` runs a recorded `CommandBuffer`, and `Device::read_texture`
copies a colour texture back to host memory. Textures live in a device-local memory block
and buffers in a host-visible one, so discrete GPUs can hold colour and depth images.

The headless tests in `tests/` skip, rather than fail, on a machine with a Vulkan loader but
no installed driver.

Vulkan `copy_texture` copies a region between two colour textures of the same format.
Two-sided stencil state uses dynamic stencil reference set with
`CommandEncoder::set_stencil_reference`. Both are unsupported on DX12.

Resources are released with `Device::release_texture`, `Device::release_buffer` and
`Device::reset_bindings`, which destroy the native objects and return descriptor sets to the
pool.

## Examples

The examples are Windows-only and open a plain Win32 window:

```sh
cargo run -p tpt-prism-gpu --example clear_window -- 600
cargo run -p tpt-prism-gpu --example triangle -- 600
cargo run -p tpt-prism-gpu --example textured_quad -- 600
cargo run -p tpt-prism-gpu --example cube -- 600
cargo run -p tpt-prism-gpu --example dx12_clear_window -- 600
cargo run -p tpt-prism-gpu --example dx12_triangle -- 600
cargo run -p tpt-prism-gpu --example dx12_textured_quad -- 600
cargo run -p tpt-prism-gpu --example dx12_cube -- 600
```

Each prints the adapter name and the frame count. The `dx12_*` examples use DX12 and the
others use Vulkan.

## Shaders and bindings

- Shaders are compiled offline (`glslangValidator` for SPIR-V, `dxc` for DXIL) and
  embedded with `include_bytes!`: triangle, textured quad, cube, lit cube, shadow (depth
  only) and sprite. There is no runtime shader compiler. See
  [CONTRIBUTING.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CONTRIBUTING.md#shader-workflow-offline-no-runtime-compiler).
- The Vulkan binding is `ash`, generated upstream from `vk.xml`. The DX12 binding is the
  `windows` crate. The Metal binding is `objc2-metal`. No `bindgen` runs in CI.

## Build notes

- This crate has no `build.rs` of its own. Some dependencies have build scripts that only
  emit `cfg` flags. They are listed in
  [scripts/build-script-allowlist.txt](https://github.com/tpt-solutions/tpt-prism/blob/master/scripts/build-script-allowlist.txt).
- The `unsafe` code is confined to this crate. Every other crate sets `unsafe_code = "deny"`.

## Licence

Dual-licensed under either of [MIT](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE),
at your option. Copyright (c) 2026 TPT Solutions.
