// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::marker::PhantomData;

use tpt_prism_contracts::requires;
use tpt_prism_contracts::{Idle, InComputePass, InRenderPass, State};
use tpt_prism_image::memory::{Allocation, StorageBuffer};
use tpt_prism_image::Texture;
use tpt_prism_pipeline::bindings::{BindGroup, MAX_BIND_GROUPS};
use tpt_prism_pipeline::{Brand, Framebuffer, GraphicsPipeline, RenderPass};

/// Index element type for [`CommandEncoder::bind_index_buffer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexType {
    /// 16-bit indices.
    U16,
    /// 32-bit indices.
    U32,
}

/// How a texture is used next. Used by [`CommandEncoder::transition_texture`] to move
/// an image between a depth target and a shader input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageUsage {
    /// Written as a depth attachment by a render pass. Requires a depth format.
    DepthTarget,
    /// Written as a colour attachment by a render pass.
    ColorTarget,
    /// Read by shaders through a bind group.
    ShaderRead,
}

/// One recorded command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    /// Moves a texture to the state needed by `usage`, between render passes.
    TransitionTexture {
        /// Texture memory.
        allocation: Allocation,
        /// The usage the texture is moved to.
        usage: ImageUsage,
    },
    /// Copies the top-left `width` x `height` texels of mip 0, layer 0 from `src` to `dst`.
    /// Recorded outside a render pass.
    CopyTexture {
        /// Source texture memory.
        src: Allocation,
        /// Destination texture memory.
        dst: Allocation,
        /// Copied width in texels.
        width: u32,
        /// Copied height in texels.
        height: u32,
    },
    /// Starts a render pass on a framebuffer.
    BeginRenderPass {
        /// Render pass id.
        render_pass: u64,
        /// Framebuffer id.
        framebuffer: u64,
    },
    /// Ends the current render pass.
    EndRenderPass,
    /// Starts a compute pass (stub for v1.0).
    BeginComputePass,
    /// Ends the current compute pass (stub for v1.0).
    EndComputePass,
    /// Sets the stencil reference value for the draws that follow.
    SetStencilReference {
        /// The reference value that stencil tests compare against.
        value: u32,
    },
    /// Binds a graphics pipeline.
    BindPipeline {
        /// Pipeline id.
        pipeline: u64,
    },
    /// Binds a vertex buffer to a slot.
    BindVertexBuffer {
        /// Binding slot.
        slot: u32,
        /// Buffer memory.
        allocation: Allocation,
    },
    /// Binds an index buffer.
    BindIndexBuffer {
        /// Buffer memory.
        allocation: Allocation,
        /// Index element type.
        index_type: IndexType,
    },
    /// Binds a bind group to a set index.
    BindGroup {
        /// Set index, below [`tpt_prism_pipeline::bindings::MAX_BIND_GROUPS`].
        set: u32,
        /// Bind group id.
        group: u64,
    },
    /// Non-indexed draw.
    Draw {
        /// Index of the first vertex.
        first_vertex: u32,
        /// Vertex count.
        vertices: u32,
        /// Instance count.
        instances: u32,
    },
    /// Indexed draw.
    DrawIndexed {
        /// Index count.
        indices: u32,
        /// Instance count.
        instances: u32,
    },
}

/// A finished, immutable list of commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandBuffer {
    commands: Vec<Command>,
}

impl CommandBuffer {
    /// The recorded commands, in order.
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// Appends `other`'s commands after this buffer's, so several passes can be
    /// submitted together.
    pub fn extend(&mut self, other: CommandBuffer) {
        self.commands.extend(other.commands);
    }
}

/// Records commands in state `S`, for the brand `'b` of one render pass.
#[must_use = "an encoder must be finished or it discards its commands"]
#[derive(Debug)]
pub struct CommandEncoder<'b, S: State> {
    commands: Vec<Command>,
    _state: PhantomData<(S, Brand<'b>)>,
}

impl<'b, S: State> CommandEncoder<'b, S> {
    fn transition<T: State>(self) -> CommandEncoder<'b, T> {
        CommandEncoder {
            commands: self.commands,
            _state: PhantomData,
        }
    }

    fn record(&mut self, command: Command) {
        self.commands.push(command);
    }
}

impl<'b> CommandEncoder<'b, Idle> {
    /// Starts an empty encoder.
    pub fn new() -> Self {
        Self {
            commands: Vec::new(),
            _state: PhantomData,
        }
    }

    /// Begins a render pass. The framebuffer must belong to the same render pass
    /// brand `'b`.
    pub fn begin_render_pass(
        mut self,
        render_pass: &RenderPass<'b>,
        framebuffer: &Framebuffer<'b, '_>,
    ) -> CommandEncoder<'b, InRenderPass> {
        self.record(Command::BeginRenderPass {
            render_pass: render_pass.id(),
            framebuffer: framebuffer.id(),
        });
        self.transition()
    }

    /// Moves `texture` to the state `usage` needs. Call between render passes: a
    /// pass that writes the texture as a depth target must be followed by a
    /// transition to [`ImageUsage::ShaderRead`] before a pass samples it.
    pub fn transition_texture(mut self, texture: &Texture, usage: ImageUsage) -> Self {
        self.record(Command::TransitionTexture {
            allocation: texture.allocation(),
            usage,
        });
        self
    }

    /// Copies the top-left `width` x `height` texels of mip 0, layer 0 from `src` to `dst`.
    /// Both must be colour textures of the same format, each at least that large. Call
    /// between render passes. Each texture keeps the layout it had before the copy.
    pub fn copy_texture(
        mut self,
        src: &Texture,
        dst: &Texture,
        width: u32,
        height: u32,
    ) -> Self {
        self.record(Command::CopyTexture {
            src: src.allocation(),
            dst: dst.allocation(),
            width,
            height,
        });
        self
    }

    /// Begins a compute pass. Compute is a stub in v1.0.
    pub fn begin_compute_pass(mut self) -> CommandEncoder<'b, InComputePass> {
        self.record(Command::BeginComputePass);
        self.transition()
    }

    /// Finishes recording.
    pub fn finish(self) -> CommandBuffer {
        CommandBuffer {
            commands: self.commands,
        }
    }
}

impl Default for CommandEncoder<'_, Idle> {
    fn default() -> Self {
        Self::new()
    }
}

impl<'b> CommandEncoder<'b, InRenderPass> {
    /// Binds a pipeline. The pipeline must belong to the same render pass brand.
    pub fn bind_pipeline(&mut self, pipeline: &GraphicsPipeline<'b>) {
        self.record(Command::BindPipeline {
            pipeline: pipeline.id(),
        });
    }

    /// Binds a vertex buffer to `slot`.
    pub fn bind_vertex_buffer(&mut self, slot: u32, buffer: &StorageBuffer) {
        self.record(Command::BindVertexBuffer {
            slot,
            allocation: buffer.allocation(),
        });
    }

    /// Binds an index buffer.
    pub fn bind_index_buffer(&mut self, buffer: &StorageBuffer, index_type: IndexType) {
        self.record(Command::BindIndexBuffer {
            allocation: buffer.allocation(),
            index_type,
        });
    }

    /// Binds a bind group to `set`.
    ///
    /// # Contracts
    /// - requires: `set < MAX_BIND_GROUPS`
    pub fn bind_group(&mut self, set: u32, group: &BindGroup<'_>) {
        requires!(
            (set as usize) < MAX_BIND_GROUPS,
            "bind group set index out of range"
        );
        self.record(Command::BindGroup {
            set,
            group: group.id(),
        });
    }

    /// Sets the stencil reference value for the draws that follow. A pipeline with stencil
    /// state needs a reference value before its first draw.
    pub fn set_stencil_reference(&mut self, value: u32) {
        self.record(Command::SetStencilReference { value });
    }

    /// Records a non-indexed draw of `vertices` vertices, starting at vertex 0, with `instances`
    /// instances.
    pub fn draw(&mut self, vertices: u32, instances: u32) {
        self.record(Command::Draw {
            first_vertex: 0,
            vertices,
            instances,
        });
    }

    /// Records a non-indexed draw of `vertices` vertices starting at `first_vertex`, one instance.
    pub fn draw_range(&mut self, first_vertex: u32, vertices: u32) {
        self.record(Command::Draw {
            first_vertex,
            vertices,
            instances: 1,
        });
    }

    /// Records an indexed draw.
    pub fn draw_indexed(&mut self, indices: u32, instances: u32) {
        self.record(Command::DrawIndexed { indices, instances });
    }

    /// Ends the render pass and returns to `Idle`.
    pub fn end(mut self) -> CommandEncoder<'b, Idle> {
        self.record(Command::EndRenderPass);
        self.transition()
    }
}

impl<'b> CommandEncoder<'b, InComputePass> {
    /// Ends the compute pass and returns to `Idle`.
    pub fn end(mut self) -> CommandEncoder<'b, Idle> {
        self.record(Command::EndComputePass);
        self.transition()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_prism_image::memory::HostArena;
    use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};
    use tpt_prism_pipeline::{
        with_render_pass, AttachmentDesc, ColorBlendState, GraphicsPipelineDesc, LoadOp,
        RasterizationState, RenderPassDesc, Scissor, Shader, StoreOp, VertexInputState, Viewport,
    };

    const SHADER: Shader = Shader {
        spirv: &[],
        msl: &[],
        dxil: &[],
    };

    fn pipeline_desc() -> GraphicsPipelineDesc {
        GraphicsPipelineDesc {
            vertex_shader: SHADER,
            fragment_shader: SHADER,
            vertex_input: VertexInputState::default(),
            rasterization: RasterizationState::default(),
            depth_stencil: None,
            color_blend: ColorBlendState::default(),
            viewport: Viewport {
                x: 0.0,
                y: 0.0,
                width: 4.0,
                height: 4.0,
                min_depth: 0.0,
                max_depth: 1.0,
            },
            scissor: Scissor {
                x: 0,
                y: 0,
                width: 4,
                height: 4,
            },
            subpass: 0,
            bind_group_layouts: Vec::new(),
        }
    }

    #[test]
    fn draw_inside_render_pass_is_recorded_in_order() {
        with_render_pass(RenderPassDesc::default(), |rp| {
            let fb = rp.create_framebuffer(Vec::new()).unwrap();
            let pipeline = rp.create_graphics_pipeline(pipeline_desc()).unwrap();

            let mut pass = CommandEncoder::new().begin_render_pass(&rp, &fb);
            pass.bind_pipeline(&pipeline);
            pass.draw(3, 1);
            let buffer = pass.end().finish();

            assert_eq!(
                buffer.commands(),
                &[
                    Command::BeginRenderPass {
                        render_pass: rp.id(),
                        framebuffer: fb.id(),
                    },
                    Command::BindPipeline {
                        pipeline: pipeline.id(),
                    },
                    Command::Draw {
                        first_vertex: 0,
                        vertices: 3,
                        instances: 1,
                    },
                    Command::EndRenderPass,
                ]
            );
        })
        .unwrap();
    }

    #[test]
    fn indexed_draw_and_buffer_binds_are_recorded() {
        let mut arena = HostArena::new(1024);
        let vertices = StorageBuffer::new(&mut arena, 64, 4).unwrap();
        let indices = StorageBuffer::new(&mut arena, 32, 4).unwrap();

        with_render_pass(RenderPassDesc::default(), |rp| {
            let fb = rp.create_framebuffer(Vec::new()).unwrap();
            let mut pass = CommandEncoder::new().begin_render_pass(&rp, &fb);
            pass.bind_vertex_buffer(0, &vertices);
            pass.bind_index_buffer(&indices, IndexType::U16);
            pass.draw_indexed(6, 2);
            let buffer = pass.end().finish();

            assert_eq!(
                buffer.commands()[1],
                Command::BindVertexBuffer {
                    slot: 0,
                    allocation: vertices.allocation(),
                }
            );
            assert_eq!(
                buffer.commands()[3],
                Command::DrawIndexed {
                    indices: 6,
                    instances: 2,
                }
            );
        })
        .unwrap();
    }

    #[test]
    fn bind_group_is_recorded_with_its_set() {
        use tpt_prism_pipeline::bindings::{BindGroupLayout, BindingResource};
        let layout = BindGroupLayout::default();
        let group = BindGroup::new(&layout, Vec::<(u32, BindingResource<'_>)>::new()).unwrap();
        with_render_pass(RenderPassDesc::default(), |rp| {
            let fb = rp.create_framebuffer(Vec::new()).unwrap();
            let mut pass = CommandEncoder::new().begin_render_pass(&rp, &fb);
            pass.bind_group(1, &group);
            let buffer = pass.end().finish();
            assert_eq!(
                buffer.commands()[1],
                Command::BindGroup {
                    set: 1,
                    group: group.id(),
                }
            );
        })
        .unwrap();
    }

    #[test]
    fn copy_between_passes_is_recorded_with_its_extent() {
        let mut arena = HostArena::new(1 << 20);
        let desc = TextureDesc {
            width: 4,
            height: 4,
            array_layers: 1,
            mip_levels: 1,
            format: Format::Rgba8Unorm,
        };
        let src = Texture::new(&mut arena, desc).unwrap();
        let dst = Texture::new(&mut arena, desc).unwrap();
        let buffer = CommandEncoder::new()
            .copy_texture(&src, &dst, 3, 2)
            .finish();
        assert_eq!(
            buffer.commands(),
            &[Command::CopyTexture {
                src: src.allocation(),
                dst: dst.allocation(),
                width: 3,
                height: 2,
            }]
        );
    }

    #[test]
    fn draw_range_records_its_first_vertex() {
        with_render_pass(RenderPassDesc::default(), |rp| {
            let fb = rp.create_framebuffer(Vec::new()).unwrap();
            let mut pass = CommandEncoder::new().begin_render_pass(&rp, &fb);
            pass.draw_range(6, 3);
            let buffer = pass.end().finish();
            assert_eq!(
                buffer.commands()[1],
                Command::Draw {
                    first_vertex: 6,
                    vertices: 3,
                    instances: 1,
                }
            );
        })
        .unwrap();
    }

    #[test]
    fn compute_pass_round_trips_to_idle() {
        let encoder = CommandEncoder::new().begin_compute_pass().end();
        let buffer = encoder.finish();
        assert_eq!(
            buffer.commands(),
            &[Command::BeginComputePass, Command::EndComputePass]
        );
    }

    #[test]
    fn colour_attachment_pass_round_trips_to_idle() {
        // Exercises a pass with a real colour attachment and framebuffer view.
        let desc = RenderPassDesc {
            color_attachments: vec![AttachmentDesc {
                format: Format::Rgba8Unorm,
                load_op: LoadOp::Clear,
                store_op: StoreOp::Store,
            }],
            ..Default::default()
        };
        let mut arena = HostArena::new(1 << 20);
        let texture = Texture::new(
            &mut arena,
            TextureDesc {
                width: 4,
                height: 4,
                array_layers: 1,
                mip_levels: 1,
                format: Format::Rgba8Unorm,
            },
        )
        .unwrap();
        let view = texture
            .view(SubresourceRange {
                base_mip: 0,
                mip_count: 1,
                base_layer: 0,
                layer_count: 1,
            })
            .unwrap();
        with_render_pass(desc, |rp| {
            let fb = rp.create_framebuffer(vec![view]).unwrap();
            let pass = CommandEncoder::new().begin_render_pass(&rp, &fb);
            let buffer = pass.end().finish();
            assert_eq!(buffer.commands().len(), 2);
        })
        .unwrap();
    }
}

#[cfg(kani)]
mod verification {
    use super::*;
    use tpt_prism_pipeline::{with_render_pass, RenderPassDesc};

    /// Any draw recorded inside a render pass stores exactly the arguments
    /// passed, and the pass closes back to `Idle` with the end marker last.
    #[kani::proof]
    #[kani::unwind(4)]
    fn draw_records_exact_arguments_and_closes_pass() {
        let vertices: u32 = kani::any();
        let instances: u32 = kani::any();
        with_render_pass(RenderPassDesc::default(), |rp| {
            let fb = rp.create_framebuffer(Vec::new()).unwrap();
            let mut pass = CommandEncoder::new().begin_render_pass(&rp, &fb);
            pass.draw(vertices, instances);
            let buffer = pass.end().finish();
            let commands = buffer.commands();
            kani::assert(commands.len() == 3, "three commands expected");
            kani::assert(
                commands[1]
                    == Command::Draw {
                        first_vertex: 0,
                        vertices,
                        instances,
                    },
                "draw arguments preserved",
            );
            kani::assert(commands[2] == Command::EndRenderPass, "pass closed");
        })
        .unwrap();
    }
}
