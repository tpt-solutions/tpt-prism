# tpt-prism

A zero-build-script, formally-contracted GPU rasterisation substrate. This is the umbrella
crate: it re-exports the layer crates and a `prelude` with the types most code uses.

## Layers

| Crate | Role |
| --- | --- |
| `tpt-prism-contracts` | Type-state markers and the `requires!` / `ensures!` macros |
| `tpt-prism-surface` | Window handles, surfaces, swapchains, the frame lifecycle |
| `tpt-prism-pipeline` | Render passes, framebuffers, pipelines, bind groups |
| `tpt-prism-command` | Type-state command recording |
| `tpt-prism-image` | Textures, image views, samplers, uniform buffers, the allocator |

The native backends are in `tpt-prism-gpu`, which is not re-exported here. Add it as a
separate dependency.

## Example

```rust
use tpt_prism::prelude::*;

let mut memory = HostArena::new(1 << 20);
let uniform = UniformBuffer::new(&mut memory, 64).unwrap();
let mvp = Mat4::perspective_rh_zo(std::f32::consts::FRAC_PI_3, 4.0 / 3.0, 0.1, 10.0)
    .multiply(Mat4::translation(0.0, 0.0, -3.0));
uniform.update_mat4(&mut memory, &mvp).unwrap();
```

## Design

Prism trusts its caller. It does not validate untrusted input or track error scopes. Invalid
states the type system can express are type-state. Invalid inputs it cannot express return
`Result` at construction. Preconditions use contracts, which are checked in debug builds.

## Licence

Dual-licensed under either of [MIT](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT) or [Apache-2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE),
at your option. Copyright (c) 2026 TPT Solutions.
