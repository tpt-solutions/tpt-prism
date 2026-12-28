# tpt-prism-pipeline

Render passes, framebuffers, graphics pipelines and bind groups for
[tpt-prism](https://github.com/tpt-solutions/tpt-prism).

## What it provides

- **`with_render_pass`**: creates a `RenderPass` inside a closure. The pass has an invariant
  lifetime brand, so a pipeline or framebuffer made from it cannot be used with a different
  pass. The brand can only exist inside the closure, so it cannot be forged.
- **`Framebuffer`**: binds `ImageView`s to a pass, checking formats and extents at
  construction. `create_external_framebuffer` makes one whose images the backend owns, such
  as swapchain images.
- **`GraphicsPipeline`**: vertex input, rasterisation (cull mode, front face), depth and
  stencil state, colour blending, viewport and scissor. Explicit state, no defaults
  applied behind your back.
- **Blending and write masks**: `BlendState` is `Disabled`, `SourceOver` (straight alpha) or
  `Premultiplied`. `ColorWriteMask` on `ColorBlendState` chooses which channels a pipeline
  writes; it defaults to all four.
- **Stencil**: `DepthStencilState::stencil` is a two-sided `StencilState` with `front` and
  `back` faces, each with its own compare and ops. `StencilOp` includes `IncrementWrap` and
  `DecrementWrap`. The reference value is not part of the pipeline; it is set per draw on the
  command encoder.
- **`bindings`**: `BindGroupLayout` and `BindGroup`, checked at construction.
  `MAX_BIND_GROUPS` bounds the number of sets.
- **Depth attachments**: a pass may have one depth attachment. Depth state on a pipeline
  requires that attachment, and stencil state requires a stencil-capable format.
- **Content ids**: render passes, framebuffers, pipelines and bind groups get ids that are
  hashes of their descriptions. An identical description gives the same id, so a frame that
  rebuilds them reuses the objects the backend already holds. `Framebuffer::views` returns the
  views bound to a framebuffer.

Dynamic rendering is not provided (spec 4).

## Example

```rust
use tpt_prism_pipeline::{with_render_pass, AttachmentDesc, LoadOp, RenderPassDesc, StoreOp};
use tpt_prism_image::Format;

let pass = RenderPassDesc {
    color_attachments: vec![AttachmentDesc {
        format: Format::Bgra8Unorm,
        load_op: LoadOp::Clear,
        store_op: StoreOp::Store,
    }],
    clear_color: [0.1, 0.2, 0.4, 1.0],
    ..Default::default()
};

with_render_pass(pass, |rp| {
    // The framebuffer's images belong to the swapchain; only the extent is known here.
    let framebuffer = rp.create_external_framebuffer((800, 600));
    assert_eq!(framebuffer.extent(), (800, 600));
})
.unwrap();
```

## Status

Pass, framebuffer and pipeline descriptions are complete for v0.1. Backends consume them in
`tpt-prism-gpu`, where Vulkan and DX12 render triangles, textured cubes and, through
`tpt-nova`, lit cubes with a shadow map and sprites on Windows. Stencil reference and
stencil state are Vulkan-only so far; DX12 reports them as unsupported.


## Licence

Dual-licensed under either of

- [MIT licence](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT)
- [Apache licence, version 2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE)

at your option. Copyright (c) 2026 TPT Solutions.
