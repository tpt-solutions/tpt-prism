# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- `RenderPass` with an invariant lifetime brand, created by `with_render_pass`.
- `Framebuffer`, including `create_external_framebuffer` for backend-owned images.
- `GraphicsPipeline` with vertex input, rasterisation, depth and stencil state, SourceOver blending, viewport and scissor.
- `bindings` module: `BindGroupLayout` and `BindGroup`, checked at construction.
- `RenderPassDesc::clear_depth` for the depth clear value.
- Content-hash ids (FNV-1a) for render passes, framebuffers and graphics pipelines. Equal descriptions give equal ids.
- `Framebuffer::views` returns the views bound to a framebuffer.

- `StencilOp::IncrementWrap` and `StencilOp::DecrementWrap`.
- `BlendState::Premultiplied` for premultiplied-alpha blending.
- `ColorWriteMask`, set on `ColorBlendState::write_mask`. Defaults to all four channels.

### Changed

- Depth state on a pipeline requires a depth attachment in the pass.
- Bind group ids are content hashes of the layout and resources, replacing a global counter.
- Breaking: `DepthStencilState::stencil` is a two-sided `StencilState` with `front` and `back` `StencilFaceState`s, a read mask and a write mask. The stencil reference value is set per draw on the command encoder.
