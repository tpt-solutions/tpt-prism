# tpt-prism-command

Type-state command recording for [tpt-prism](https://github.com/tpt-solutions/tpt-prism).

`CommandEncoder<State>` records commands into a `CommandBuffer`. The state says what
is legal right now, so an illegal call does not compile:

- `Idle`: the start state. A render pass or compute pass can begin here.
- `InRenderPass`: `bind_pipeline`, `bind_vertex_buffer`, `bind_index_buffer`,
  `bind_group`, `set_stencil_reference`, `draw`, `draw_range` and `draw_indexed` exist
  only here. `draw_range` starts at a given vertex, so many draws can share one buffer.
- `InComputePass`: a stub. Compute is out of scope for v0.1.

Between render passes, `transition_texture(&texture, ImageUsage)` moves a texture to the
state the next use needs: `DepthTarget`, `ColorTarget` (a colour attachment) or `ShaderRead`.
A pass that writes a depth target must be followed by a transition to `ImageUsage::ShaderRead`
before a later pass samples it. `copy_texture(&src, &dst, width, height)` copies the top-left
region of mip 0, layer 0 between two colour textures of the same format; each texture keeps the
layout it had. `CommandBuffer::extend` joins several passes into one submission.

Recorded commands refer to resources by the ids the backend assigned. A backend executes the
buffer in `tpt-prism-gpu`.

## Example

```rust
use tpt_prism_command::CommandEncoder;
use tpt_prism_image::Format;
use tpt_prism_pipeline::{with_render_pass, AttachmentDesc, LoadOp, RenderPassDesc, StoreOp};

with_render_pass(
    RenderPassDesc {
        color_attachments: vec![AttachmentDesc {
            format: Format::Bgra8Unorm,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
        }],
        ..Default::default()
    },
    |rp| {
        let framebuffer = rp.create_external_framebuffer((800, 600));
        // A clear-only pass: begin and end, with nothing drawn.
        let commands = CommandEncoder::new()
            .begin_render_pass(&rp, &framebuffer)
            .end()
            .finish();
        let _ = commands;
    },
)
.unwrap();
```

Calling `draw` outside a render pass is rejected by the compiler:

```rust,compile_fail
use tpt_prism_command::CommandEncoder;
let mut encoder = CommandEncoder::new();
encoder.draw(3, 1);
```

## Status

The type-state machine and the draw recording are complete. Kani proves that a recorded draw
produces the exact arguments and closes its pass.


## Licence

Dual-licensed under either of

- [MIT licence](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT)
- [Apache licence, version 2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE)

at your option. Copyright (c) 2026 TPT Solutions.
