# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- `CommandEncoder<State>` type-state with `Idle`, `InRenderPass` and `InComputePass`.
- Recording for `begin_render_pass`, `bind_pipeline`, vertex and index buffers, bind groups, `draw` and `draw_indexed`.
- `compile_fail` doctest that `draw` outside a render pass does not compile.
- Kani harness for draw recording.
- `CommandEncoder::transition_texture` and the `ImageUsage` enum (depth target, shader read) for moving a texture between passes.
- `CommandBuffer::extend` to append one buffer's commands after another's.
- `ImageUsage::ColorTarget`, which moves a texture to the colour attachment layout.
- `CommandEncoder::draw_range` and `Command::Draw`'s `first_vertex`, for drawing a run of vertices from a shared buffer.
- `CommandEncoder::set_stencil_reference`, the per-draw stencil reference value.
- `CommandEncoder::copy_texture`, which copies a region of mip 0, layer 0 between two colour textures of the same format.

### Fixed

- The doc comment of `CommandEncoder::draw` was missing; it had been left on `set_stencil_reference`.
