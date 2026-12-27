// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, Ordering};

pub mod bindings;

use bindings::{BindGroupLayout, MAX_BIND_GROUPS};
use tpt_prism_image::{Format, ImageView};

/// Invariant brand. Two brands are equal only if they come from the same
/// [`with_render_pass`] call.
pub type Brand<'b> = PhantomData<fn(&'b ()) -> &'b ()>;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

fn next_id() -> u64 {
    NEXT_ID.fetch_add(1, Ordering::Relaxed)
}

pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a over `bytes`, continuing from `seed`.
pub(crate) fn fnv1a(seed: u64, bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(seed, |h, &b| (h ^ u64::from(b)).wrapping_mul(FNV_PRIME))
}

/// Content id of a render pass. Equal descriptions get equal ids, so a frame that
/// rebuilds its pass gets the id its pipelines were registered under.
/// Content id of a framebuffer made from views: the render pass id and, for each
/// view, the texture's memory range and the view's subresource range.
fn framebuffer_id(render_pass: u64, views: &[ImageView<'_>]) -> u64 {
    let mut h = fnv1a(FNV_OFFSET, &render_pass.to_le_bytes());
    for view in views {
        let a = view.texture().allocation();
        h = fnv1a(h, &a.offset().to_le_bytes());
        h = fnv1a(h, &a.size().to_le_bytes());
        h = fnv1a(h, format!("{:?}", view.range()).as_bytes());
    }
    h
}

fn render_pass_id(desc: &RenderPassDesc) -> u64 {
    fnv1a(FNV_OFFSET, format!("{desc:?}").as_bytes())
}

/// Content id of a pipeline: its shader bytes, state and render pass id. Equal
/// inputs give equal ids, so a frame that rebuilds its pipeline reuses the
/// native object registered under that id.
fn pipeline_id(desc: &GraphicsPipelineDesc, render_pass: u64) -> u64 {
    let mut h = fnv1a(FNV_OFFSET, &render_pass.to_le_bytes());
    for shader in [desc.vertex_shader, desc.fragment_shader] {
        h = fnv1a(h, shader.spirv);
        h = fnv1a(h, shader.msl);
        h = fnv1a(h, shader.dxil);
    }
    let state = (
        &desc.vertex_input,
        &desc.rasterization,
        &desc.depth_stencil,
        &desc.color_blend,
        &desc.viewport,
        &desc.scissor,
        desc.subpass,
        &desc.bind_group_layouts,
    );
    fnv1a(h, format!("{state:?}").as_bytes())
}

/// What the pass does with an attachment on entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadOp {
    /// Clear to a fixed value.
    Clear,
    /// Keep existing contents.
    Load,
    /// Contents are undefined on entry.
    DontCare,
}

/// What the pass does with an attachment on exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreOp {
    /// Write results back.
    Store,
    /// Results may be discarded.
    DontCare,
}

/// Description of one attachment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentDesc {
    /// Attachment format.
    pub format: Format,
    /// Load behaviour.
    pub load_op: LoadOp,
    /// Store behaviour.
    pub store_op: StoreOp,
}

/// A dependency between subpasses. `None` means the external scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubpassDependency {
    /// Source subpass, or `None` for external.
    pub src_subpass: Option<u32>,
    /// Destination subpass.
    pub dst_subpass: u32,
}

/// Render pass description. v1.0 uses one subpass.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RenderPassDesc {
    /// Colour attachments, in order.
    pub color_attachments: Vec<AttachmentDesc>,
    /// Optional depth attachment.
    pub depth_attachment: Option<AttachmentDesc>,
    /// Dependencies between subpasses.
    pub dependencies: Vec<SubpassDependency>,
    /// Colour cleared by `LoadOp::Clear` attachments, RGBA. Defaults to transparent black.
    pub clear_color: [f32; 4],
    /// Depth cleared by a `LoadOp::Clear` depth attachment. Defaults to 0.0, which
    /// is the near plane for depth in [0, 1]; set 1.0 for standard depth testing.
    pub clear_depth: f32,
}

/// Errors from pipeline and pass creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipelineError {
    /// v1.0 has one subpass; any other index is rejected.
    InvalidSubpass {
        /// Index that was requested.
        index: u32,
    },
    /// A dependency refers to a subpass that does not exist.
    InvalidDependency,
    /// Viewport width or height is not positive.
    InvalidViewport,
    /// Depth/stencil state was given but the pass has no depth attachment.
    DepthStencilWithoutAttachment,
    /// A vertex attribute refers to a missing binding or runs past its stride.
    /// Stencil state was given but the depth attachment has no stencil component.
    StencilWithoutStencilFormat,
    /// More bind group layouts than [`MAX_BIND_GROUPS`].
    TooManyBindGroups {
        /// Number of layouts supplied.
        count: usize,
    },
    /// A vertex attribute refers to a missing binding or runs past its stride.
    InvalidVertexAttribute {
        /// Shader location of the attribute.
        location: u32,
    },
}

/// Errors from framebuffer creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FramebufferError {
    /// The number of views does not match the pass attachments.
    AttachmentCount {
        /// Attachments the pass expects.
        expected: usize,
        /// Views supplied.
        actual: usize,
    },
    /// A view's format does not match the attachment at `index`.
    FormatMismatch {
        /// Attachment index.
        index: usize,
    },
    /// A view's extent differs from the first view's extent.
    ExtentMismatch {
        /// Attachment index.
        index: usize,
    },
}

/// Runs `f` with a fresh render pass brand. Pipelines, framebuffers and encoders
/// must be created and used inside `f`.
///
/// # Errors
/// Returns [`PipelineError`] if the subpass dependencies are invalid.
pub fn with_render_pass<R>(
    desc: RenderPassDesc,
    f: impl for<'b> FnOnce(RenderPass<'b>) -> R,
) -> Result<R, PipelineError> {
    for dep in &desc.dependencies {
        if dep.dst_subpass != 0 {
            return Err(PipelineError::InvalidDependency);
        }
        if let Some(src) = dep.src_subpass {
            if src != 0 {
                return Err(PipelineError::InvalidDependency);
            }
        }
    }
    let id = render_pass_id(&desc);
    Ok(f(RenderPass {
        desc,
        id,
        _brand: PhantomData,
    }))
}

/// A render pass with brand `'b`.
#[derive(Debug)]
pub struct RenderPass<'b> {
    desc: RenderPassDesc,
    id: u64,
    _brand: Brand<'b>,
}

impl<'b> RenderPass<'b> {
    /// Unique identifier, used when recording commands.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The description this pass was created from.
    pub const fn desc(&self) -> &RenderPassDesc {
        &self.desc
    }

    /// Creates a framebuffer that binds `views` to this pass.
    ///
    /// # Errors
    /// Returns [`FramebufferError`] if the views do not match the attachments.
    pub fn create_framebuffer<'v>(
        &self,
        views: Vec<ImageView<'v>>,
    ) -> Result<Framebuffer<'b, 'v>, FramebufferError> {
        let expected: Vec<Format> = self
            .desc
            .color_attachments
            .iter()
            .map(|a| a.format)
            .chain(self.desc.depth_attachment.map(|a| a.format))
            .collect();
        if expected.len() != views.len() {
            return Err(FramebufferError::AttachmentCount {
                expected: expected.len(),
                actual: views.len(),
            });
        }
        let mut extent = None;
        for (index, (view, format)) in views.iter().zip(&expected).enumerate() {
            if view.format() != *format {
                return Err(FramebufferError::FormatMismatch { index });
            }
            match extent {
                None => extent = Some(view.extent()),
                Some(first) if first != view.extent() => {
                    return Err(FramebufferError::ExtentMismatch { index });
                }
                Some(_) => {}
            }
        }
        Ok(Framebuffer {
            id: framebuffer_id(self.id, &views),
            extent: extent.unwrap_or((1, 1)),
            views,
            external: false,
            _brand: PhantomData,
        })
    }

    /// Creates a framebuffer whose images are owned by the backend (for example
    /// swapchain images). Only the extent is known here; the backend checks it
    /// against the image it substitutes.
    pub fn create_external_framebuffer(&self, extent: (u32, u32)) -> Framebuffer<'b, 'static> {
        Framebuffer {
            views: Vec::new(),
            extent,
            id: next_id(),
            external: true,
            _brand: PhantomData,
        }
    }

    /// Creates a pipeline bound to this pass.
    ///
    /// # Errors
    /// Returns [`PipelineError`] if the description does not match this pass.
    pub fn create_graphics_pipeline(
        &self,
        desc: GraphicsPipelineDesc,
    ) -> Result<GraphicsPipeline<'b>, PipelineError> {
        if desc.subpass != 0 {
            return Err(PipelineError::InvalidSubpass {
                index: desc.subpass,
            });
        }
        if desc.viewport.width <= 0.0 || desc.viewport.height <= 0.0 {
            return Err(PipelineError::InvalidViewport);
        }
        if let Some(ds) = desc.depth_stencil {
            let attachment = self
                .desc
                .depth_attachment
                .ok_or(PipelineError::DepthStencilWithoutAttachment)?;
            if ds.stencil.is_some() && !attachment.format.has_stencil() {
                return Err(PipelineError::StencilWithoutStencilFormat);
            }
        }
        if desc.bind_group_layouts.len() > MAX_BIND_GROUPS {
            return Err(PipelineError::TooManyBindGroups {
                count: desc.bind_group_layouts.len(),
            });
        }
        desc.vertex_input.validate()?;
        Ok(GraphicsPipeline {
            id: pipeline_id(&desc, self.id),
            render_pass: self.id,
            desc,
            _brand: PhantomData,
        })
    }
}

/// Views bound to one render pass. The views must outlive the framebuffer.
#[derive(Debug)]
pub struct Framebuffer<'b, 'v> {
    views: Vec<ImageView<'v>>,
    extent: (u32, u32),
    id: u64,
    external: bool,
    _brand: Brand<'b>,
}

impl<'v> Framebuffer<'_, 'v> {
    /// Unique identifier, used when recording commands. For framebuffers made from
    /// views, the id is a content hash of the pass and the views' texture ranges, so
    /// the same framebuffer has the same id each frame.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The views bound to this framebuffer, in attachment order. Empty for external
    /// framebuffers.
    pub fn views(&self) -> &[ImageView<'v>] {
        &self.views
    }

    /// Shared extent of all attachments.
    pub const fn extent(&self) -> (u32, u32) {
        self.extent
    }

    /// Number of attachments.
    pub fn attachment_count(&self) -> usize {
        self.views.len()
    }

    /// `true` for framebuffers whose images are owned by a backend, such as
    /// swapchain images. The backend substitutes the image it has acquired.
    pub const fn is_external(&self) -> bool {
        self.external
    }
}

/// Format of one vertex attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VertexFormat {
    /// One 32-bit float.
    Float32,
    /// Two 32-bit floats.
    Float32x2,
    /// Three 32-bit floats.
    Float32x3,
    /// Four 32-bit floats.
    Float32x4,
    /// Four unsigned normalised bytes.
    Unorm8x4,
}

impl VertexFormat {
    /// Size of the attribute in bytes.
    pub const fn size(self) -> u32 {
        match self {
            VertexFormat::Float32 => 4,
            VertexFormat::Float32x2 => 8,
            VertexFormat::Float32x3 => 12,
            VertexFormat::Float32x4 => 16,
            VertexFormat::Unorm8x4 => 4,
        }
    }
}

/// A vertex buffer binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexBinding {
    /// Binding slot.
    pub binding: u32,
    /// Distance between consecutive vertices in bytes.
    pub stride: u32,
}

/// A vertex attribute read from a binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VertexAttribute {
    /// Shader input location.
    pub location: u32,
    /// Binding slot the attribute reads from.
    pub binding: u32,
    /// Attribute format.
    pub format: VertexFormat,
    /// Byte offset within the stride.
    pub offset: u32,
}

/// Vertex input state of a pipeline.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VertexInputState {
    /// Buffer bindings.
    pub bindings: Vec<VertexBinding>,
    /// Attributes.
    pub attributes: Vec<VertexAttribute>,
}

impl VertexInputState {
    fn validate(&self) -> Result<(), PipelineError> {
        for attr in &self.attributes {
            let binding = self
                .bindings
                .iter()
                .find(|b| b.binding == attr.binding)
                .ok_or(PipelineError::InvalidVertexAttribute {
                    location: attr.location,
                })?;
            let end = attr.offset.checked_add(attr.format.size());
            if end.is_none_or(|end| end > binding.stride) {
                return Err(PipelineError::InvalidVertexAttribute {
                    location: attr.location,
                });
            }
        }
        Ok(())
    }
}

/// Pre-compiled shader bytes for each backend. The bytes are produced offline
/// and embedded with `include_bytes!`. No shader compiler ships at runtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shader {
    /// SPIR-V for Vulkan.
    pub spirv: &'static [u8],
    /// Metal Shading Language library for Metal.
    pub msl: &'static [u8],
    /// DXIL for DX12.
    pub dxil: &'static [u8],
}

/// Explicit viewport. Nothing is inherited from earlier state (spec 2.5).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Viewport {
    /// Left edge in pixels.
    pub x: f32,
    /// Top edge in pixels.
    pub y: f32,
    /// Width in pixels.
    pub width: f32,
    /// Height in pixels.
    pub height: f32,
    /// Minimum depth.
    pub min_depth: f32,
    /// Maximum depth.
    pub max_depth: f32,
}

/// Explicit scissor rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scissor {
    /// Left edge in pixels.
    pub x: i32,
    /// Top edge in pixels.
    pub y: i32,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
}

/// Triangle culling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CullMode {
    /// Draw both faces.
    #[default]
    None,
    /// Cull front faces.
    Front,
    /// Cull back faces.
    Back,
}

/// Winding order of front faces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FrontFace {
    /// Counter-clockwise.
    #[default]
    Ccw,
    /// Clockwise.
    Cw,
}

/// Rasterization state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RasterizationState {
    /// Culling mode.
    pub cull_mode: CullMode,
    /// Front-face winding.
    pub front_face: FrontFace,
}

/// Comparison used by depth and stencil tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CompareOp {
    /// Always fails.
    Never,
    /// Passes when the new value is less than the stored value.
    #[default]
    Less,
    /// Passes when less than or equal.
    LessEqual,
    /// Passes when equal.
    Equal,
    /// Passes when not equal.
    NotEqual,
    /// Passes when greater than or equal.
    GreaterEqual,
    /// Passes when greater.
    Greater,
    /// Always passes.
    Always,
}

/// Stencil update applied after a test.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StencilOp {
    /// Keep the stored value.
    #[default]
    Keep,
    /// Write zero.
    Zero,
    /// Write the reference value.
    Replace,
    /// Increment, clamping at the maximum.
    IncrementClamp,
    /// Decrement, clamping at zero.
    DecrementClamp,
    /// Increment, wrapping from the maximum to zero.
    IncrementWrap,
    /// Decrement, wrapping from zero to the maximum.
    DecrementWrap,
    /// Bitwise invert.
    Invert,
}

/// Stencil test and update for one face.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StencilFaceState {
    /// Comparison against the stored value.
    pub compare: CompareOp,
    /// Operation when the stencil test fails.
    pub fail_op: StencilOp,
    /// Operation when stencil and depth tests pass.
    pub pass_op: StencilOp,
    /// Operation when the stencil test passes and the depth test fails.
    pub depth_fail_op: StencilOp,
}

/// Depth and stencil state of a pipeline. Depth write is independent of depth
/// test, so a pipeline can test without writing (or the reverse).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DepthStencilState {
    /// Whether depth testing is enabled.
    pub depth_test: bool,
    /// Whether passing fragments write their depth.
    pub depth_write: bool,
    /// Depth comparison, used when `depth_test` is set.
    pub depth_compare: CompareOp,
    /// Two-sided stencil state, if stencil is enabled.
    pub stencil: Option<StencilState>,
}

/// Two-sided stencil state. Each face has its own test and update, and the masks apply to
/// both. The reference value is not part of the pipeline: set it per draw with
/// `CommandEncoder::set_stencil_reference`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StencilState {
    /// Test and update for front-facing triangles.
    pub front: StencilFaceState,
    /// Test and update for back-facing triangles.
    pub back: StencilFaceState,
    /// Bits of the stored value that the test reads.
    pub read_mask: u8,
    /// Bits of the stored value that an update may change.
    pub write_mask: u8,
}

impl Default for StencilState {
    fn default() -> Self {
        StencilState {
            front: StencilFaceState::default(),
            back: StencilFaceState::default(),
            read_mask: 0xff,
            write_mask: 0xff,
        }
    }
}

/// Colour blending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BlendState {
    /// Write source colour unchanged.
    #[default]
    Disabled,
    /// Standard alpha blending with straight (non-premultiplied) source colour.
    SourceOver,
    /// Alpha blending with premultiplied source colour: `dst = src + dst * (1 - src.a)`.
    Premultiplied,
}

/// Which colour channels a pipeline writes. Channels that are not set keep their value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ColorWriteMask {
    /// Bit 0 is red, bit 1 green, bit 2 blue, bit 3 alpha.
    pub bits: u8,
}

impl ColorWriteMask {
    /// All four channels.
    pub const ALL: ColorWriteMask = ColorWriteMask { bits: 0b1111 };
    /// No channels: the pass writes nothing to the colour attachment.
    pub const NONE: ColorWriteMask = ColorWriteMask { bits: 0 };
}

impl Default for ColorWriteMask {
    fn default() -> Self {
        ColorWriteMask::ALL
    }
}

/// Colour blend state of a pipeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ColorBlendState {
    /// Blend mode.
    pub blend: BlendState,
    /// Channels written by the pipeline. Defaults to all four.
    pub write_mask: ColorWriteMask,
}

/// Everything needed to build a [`GraphicsPipeline`].
#[derive(Debug, Clone, PartialEq)]
pub struct GraphicsPipelineDesc {
    /// Vertex shader.
    pub vertex_shader: Shader,
    /// Fragment shader.
    pub fragment_shader: Shader,
    /// Vertex input layout.
    pub vertex_input: VertexInputState,
    /// Rasterization state.
    pub rasterization: RasterizationState,
    /// Depth/stencil state, if the pass has a depth attachment.
    pub depth_stencil: Option<DepthStencilState>,
    /// Colour blend state.
    pub color_blend: ColorBlendState,
    /// Viewport.
    pub viewport: Viewport,
    /// Scissor rectangle.
    pub scissor: Scissor,
    /// Subpass index. Must be 0 in v1.0.
    pub subpass: u32,
    /// Bind group layouts, in set order. At most [`MAX_BIND_GROUPS`].
    pub bind_group_layouts: Vec<BindGroupLayout>,
}

/// A graphics pipeline bound to the render pass with brand `'b`.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphicsPipeline<'b> {
    id: u64,
    render_pass: u64,
    desc: GraphicsPipelineDesc,
    _brand: Brand<'b>,
}

impl GraphicsPipeline<'_> {
    /// Unique identifier, used when recording commands.
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// Id of the render pass this pipeline was created for.
    pub const fn render_pass_id(&self) -> u64 {
        self.render_pass
    }

    /// The description this pipeline was created from.
    pub const fn desc(&self) -> &GraphicsPipelineDesc {
        &self.desc
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tpt_prism_image::memory::HostArena;
    use tpt_prism_image::{SubresourceRange, Texture, TextureDesc};

    const SHADER: Shader = Shader {
        spirv: &[],
        msl: &[],
        dxil: &[],
    };

    fn color(format: Format) -> AttachmentDesc {
        AttachmentDesc {
            format,
            load_op: LoadOp::Clear,
            store_op: StoreOp::Store,
        }
    }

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
                width: 640.0,
                height: 480.0,
                min_depth: 0.0,
                max_depth: 1.0,
            },
            scissor: Scissor {
                x: 0,
                y: 0,
                width: 640,
                height: 480,
            },
            subpass: 0,
            bind_group_layouts: Vec::new(),
        }
    }

    #[test]
    fn rejects_bad_subpass_dependencies() {
        let desc = RenderPassDesc {
            dependencies: vec![SubpassDependency {
                src_subpass: None,
                dst_subpass: 1,
            }],
            ..Default::default()
        };
        assert_eq!(
            with_render_pass(desc, |_| ()).err(),
            Some(PipelineError::InvalidDependency)
        );
    }

    #[test]
    fn rejects_invalid_viewport_and_subpass() {
        with_render_pass(RenderPassDesc::default(), |rp| {
            let mut desc = pipeline_desc();
            desc.viewport.width = 0.0;
            assert_eq!(
                rp.create_graphics_pipeline(desc.clone()).err(),
                Some(PipelineError::InvalidViewport)
            );
            desc.viewport.width = 640.0;
            desc.subpass = 1;
            assert_eq!(
                rp.create_graphics_pipeline(desc).err(),
                Some(PipelineError::InvalidSubpass { index: 1 })
            );
        })
        .unwrap();
    }

    #[test]
    fn depth_state_requires_depth_attachment() {
        let rp_desc = RenderPassDesc {
            color_attachments: vec![color(Format::Rgba8Unorm)],
            ..Default::default()
        };
        with_render_pass(rp_desc, |rp| {
            let mut desc = pipeline_desc();
            desc.depth_stencil = Some(DepthStencilState {
                depth_test: true,
                ..Default::default()
            });
            assert_eq!(
                rp.create_graphics_pipeline(desc).err(),
                Some(PipelineError::DepthStencilWithoutAttachment)
            );
        })
        .unwrap();
    }

    #[test]
    fn vertex_attribute_must_fit_stride() {
        let mut desc = pipeline_desc();
        desc.vertex_input = VertexInputState {
            bindings: vec![VertexBinding {
                binding: 0,
                stride: 12,
            }],
            attributes: vec![VertexAttribute {
                location: 3,
                binding: 0,
                format: VertexFormat::Float32x4,
                offset: 0,
            }],
        };
        with_render_pass(RenderPassDesc::default(), |rp| {
            assert_eq!(
                rp.create_graphics_pipeline(desc.clone()).err(),
                Some(PipelineError::InvalidVertexAttribute { location: 3 })
            );
        })
        .unwrap();
    }

    #[test]
    fn framebuffer_checks_count_format_and_extent() {
        let mut arena = HostArena::new(1 << 20);
        let make = |arena: &mut HostArena, w: u32, format: Format| {
            Texture::new(
                arena,
                TextureDesc {
                    width: w,
                    height: 4,
                    array_layers: 1,
                    mip_levels: 1,
                    format,
                },
            )
            .unwrap()
        };
        fn full(t: &Texture) -> ImageView<'_> {
            t.view(SubresourceRange {
                base_mip: 0,
                mip_count: 1,
                base_layer: 0,
                layer_count: 1,
            })
            .unwrap()
        }

        let t_color = make(&mut arena, 4, Format::Rgba8Unorm);
        let t_wide = make(&mut arena, 8, Format::Rgba8Unorm);
        let t_depth = make(&mut arena, 4, Format::Depth32Float);
        let t_wide_depth = make(&mut arena, 8, Format::Depth32Float);

        let rp_desc = RenderPassDesc {
            color_attachments: vec![color(Format::Rgba8Unorm)],
            depth_attachment: Some(color(Format::Depth32Float)),
            ..Default::default()
        };
        with_render_pass(rp_desc, |rp| {
            assert_eq!(
                rp.create_framebuffer(vec![full(&t_color)]).err(),
                Some(FramebufferError::AttachmentCount {
                    expected: 2,
                    actual: 1
                })
            );
            assert_eq!(
                rp.create_framebuffer(vec![full(&t_depth), full(&t_color)])
                    .err(),
                Some(FramebufferError::FormatMismatch { index: 0 })
            );
            assert_eq!(
                rp.create_framebuffer(vec![full(&t_color), full(&t_wide_depth)])
                    .err(),
                Some(FramebufferError::ExtentMismatch { index: 1 })
            );
            assert_eq!(
                rp.create_framebuffer(vec![full(&t_color), full(&t_wide)])
                    .err(),
                Some(FramebufferError::FormatMismatch { index: 1 })
            );
            let fb = rp
                .create_framebuffer(vec![full(&t_color), full(&t_depth)])
                .unwrap();
            assert_eq!(fb.extent(), (4, 4));
            assert_eq!(fb.attachment_count(), 2);
        })
        .unwrap();
    }

    #[test]
    fn identical_pipelines_share_an_id() {
        with_render_pass(RenderPassDesc::default(), |rp| {
            let a = rp.create_graphics_pipeline(pipeline_desc()).unwrap();
            let b = rp.create_graphics_pipeline(pipeline_desc()).unwrap();
            assert_eq!(a.id(), b.id());
        })
        .unwrap();
    }

    #[test]
    fn changed_pipeline_state_gets_a_new_id() {
        with_render_pass(RenderPassDesc::default(), |rp| {
            let a = rp.create_graphics_pipeline(pipeline_desc()).unwrap();
            let mut changed = pipeline_desc();
            changed.viewport.width += 1.0;
            let b = rp.create_graphics_pipeline(changed).unwrap();
            assert_ne!(a.id(), b.id());
        })
        .unwrap();
    }

    #[test]
    fn identical_render_passes_share_an_id() {
        let mut first = 0;
        let mut second = 0;
        with_render_pass(RenderPassDesc::default(), |rp| first = rp.id()).unwrap();
        with_render_pass(RenderPassDesc::default(), |rp| second = rp.id()).unwrap();
        assert_eq!(first, second);
    }
}

#[cfg(test)]
mod depth_and_binding_tests {
    use super::bindings::*;
    use super::*;
    use tpt_prism_image::memory::HostArena;
    use tpt_prism_image::{SubresourceRange, Texture, TextureDesc};

    const SHADER: Shader = Shader {
        spirv: &[],
        msl: &[],
        dxil: &[],
    };

    fn desc_with(
        ds: Option<DepthStencilState>,
        layouts: Vec<BindGroupLayout>,
    ) -> GraphicsPipelineDesc {
        GraphicsPipelineDesc {
            vertex_shader: SHADER,
            fragment_shader: SHADER,
            vertex_input: VertexInputState::default(),
            rasterization: RasterizationState::default(),
            depth_stencil: ds,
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
            bind_group_layouts: layouts,
        }
    }

    fn depth_pass(format: Format) -> RenderPassDesc {
        RenderPassDesc {
            depth_attachment: Some(AttachmentDesc {
                format,
                load_op: LoadOp::Clear,
                store_op: StoreOp::Store,
            }),
            ..Default::default()
        }
    }

    fn stencil_face() -> StencilFaceState {
        StencilFaceState {
            compare: CompareOp::Equal,
            pass_op: StencilOp::Replace,
            ..Default::default()
        }
    }

    #[test]
    fn depth_write_and_test_are_independent_and_stencil_needs_stencil_format() {
        let ds = DepthStencilState {
            depth_test: true,
            depth_write: false,
            depth_compare: CompareOp::LessEqual,
            stencil: None,
        };
        with_render_pass(depth_pass(Format::Depth32Float), |rp| {
            let p = rp
                .create_graphics_pipeline(desc_with(Some(ds), vec![]))
                .unwrap();
            let state = p.desc().depth_stencil.unwrap();
            assert!(state.depth_test && !state.depth_write);
        })
        .unwrap();

        let with_stencil = DepthStencilState {
            stencil: Some(StencilState {
                front: stencil_face(),
                back: stencil_face(),
                ..Default::default()
            }),
            ..ds
        };
        with_render_pass(depth_pass(Format::Depth32Float), |rp| {
            assert_eq!(
                rp.create_graphics_pipeline(desc_with(Some(with_stencil), vec![]))
                    .err(),
                Some(PipelineError::StencilWithoutStencilFormat)
            );
        })
        .unwrap();
        with_render_pass(depth_pass(Format::Depth24UnormStencil8), |rp| {
            assert!(rp
                .create_graphics_pipeline(desc_with(Some(with_stencil), vec![]))
                .is_ok());
        })
        .unwrap();
    }

    #[test]
    fn layouts_reject_duplicate_slots_and_cap_bind_groups() {
        let entry = |b| BindingEntry {
            binding: b,
            ty: BindingType::UniformBuffer,
        };
        assert_eq!(
            BindGroupLayout::new(vec![entry(0), entry(0)]),
            Err(BindingError::DuplicateBinding { binding: 0 })
        );
        with_render_pass(RenderPassDesc::default(), |rp| {
            let layouts = vec![BindGroupLayout::default(); MAX_BIND_GROUPS + 1];
            assert_eq!(
                rp.create_graphics_pipeline(desc_with(None, layouts)).err(),
                Some(PipelineError::TooManyBindGroups {
                    count: MAX_BIND_GROUPS + 1
                })
            );
        })
        .unwrap();
    }

    #[test]
    fn bind_group_must_match_layout_exactly() {
        let mut arena = HostArena::new(1 << 20);
        let uniform = tpt_prism_image::memory::StorageBuffer::new(&mut arena, 64, 4)
            .unwrap()
            .allocation();
        let texture = Texture::new(
            &mut arena,
            TextureDesc {
                width: 2,
                height: 2,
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
        let layout = BindGroupLayout::new(vec![
            BindingEntry {
                binding: 0,
                ty: BindingType::UniformBuffer,
            },
            BindingEntry {
                binding: 1,
                ty: BindingType::SampledTexture,
            },
            BindingEntry {
                binding: 2,
                ty: BindingType::Sampler,
            },
        ])
        .unwrap();

        let ok = BindGroup::new(
            &layout,
            vec![
                (0, BindingResource::UniformBuffer(uniform)),
                (1, BindingResource::SampledTexture(view)),
                (2, sampler_resource()),
            ],
        );
        assert!(ok.is_ok());

        assert_eq!(
            BindGroup::new(&layout, vec![(0, BindingResource::UniformBuffer(uniform))]).err(),
            Some(BindingError::MissingBinding { binding: 1 })
        );
        assert_eq!(
            BindGroup::new(
                &layout,
                vec![
                    (0, BindingResource::SampledTexture(view)),
                    (1, BindingResource::SampledTexture(view)),
                    (2, sampler_resource()),
                ]
            )
            .err(),
            Some(BindingError::TypeMismatch { binding: 0 })
        );
        assert_eq!(
            BindGroup::new(
                &layout,
                vec![
                    (0, BindingResource::UniformBuffer(uniform)),
                    (1, BindingResource::SampledTexture(view)),
                    (2, sampler_resource()),
                    (9, BindingResource::UniformBuffer(uniform)),
                ]
            )
            .err(),
            Some(BindingError::UnknownBinding { binding: 9 })
        );
    }

    fn sampler_resource<'v>() -> BindingResource<'v> {
        BindingResource::Sampler(tpt_prism_image::Sampler::linear_clamp_to_edge())
    }
}
