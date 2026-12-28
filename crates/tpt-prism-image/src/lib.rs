// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod memory;
pub mod uniform;

use memory::{Allocation, GpuMemory, MemoryError};

/// Texel formats supported in v1.0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// 8-bit RGBA, unsigned normalised.
    Rgba8Unorm,
    /// 8-bit RGBA, sRGB encoded.
    Rgba8UnormSrgb,
    /// 8-bit BGRA, unsigned normalised.
    Bgra8Unorm,
    /// 8-bit BGRA, sRGB encoded.
    Bgra8UnormSrgb,
    /// 16-bit float RGBA.
    Rgba16Float,
    /// 32-bit float RGBA.
    Rgba32Float,
    /// 32-bit float depth.
    Depth32Float,
    /// 24-bit unsigned normalised depth with 8-bit stencil.
    Depth24UnormStencil8,
}

impl Format {
    /// Size of one texel in bytes.
    pub const fn bytes_per_texel(self) -> u64 {
        match self {
            Format::Rgba8Unorm
            | Format::Rgba8UnormSrgb
            | Format::Bgra8Unorm
            | Format::Bgra8UnormSrgb
            | Format::Depth32Float
            | Format::Depth24UnormStencil8 => 4,
            Format::Rgba16Float => 8,
            Format::Rgba32Float => 16,
        }
    }

    /// Returns `true` for depth formats.
    pub const fn is_depth(self) -> bool {
        matches!(self, Format::Depth32Float | Format::Depth24UnormStencil8)
    }

    /// Returns `true` if the format carries a stencil component.
    pub const fn has_stencil(self) -> bool {
        matches!(self, Format::Depth24UnormStencil8)
    }
}

/// Description of a 2D texture with optional array layers and mip levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureDesc {
    /// Width of mip level 0 in texels.
    pub width: u32,
    /// Height of mip level 0 in texels.
    pub height: u32,
    /// Number of array layers.
    pub array_layers: u32,
    /// Number of mip levels.
    pub mip_levels: u32,
    /// Texel format.
    pub format: Format,
}

/// Number of mip levels in a full chain for a `width` x `height` texture.
pub const fn full_mip_count(width: u32, height: u32) -> u32 {
    let max = if width > height { width } else { height };
    32 - max.leading_zeros()
}

/// Errors from texture and view creation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageError {
    /// Width or height is zero.
    ZeroExtent,
    /// The texture has no array layers.
    ZeroArrayLayers,
    /// The requested mip count is zero or exceeds the full chain.
    InvalidMipCount {
        /// Requested mip levels.
        requested: u32,
        /// Largest valid mip count for these dimensions.
        max: u32,
    },
    /// A view range is empty.
    EmptySubresourceRange,
    /// A view range extends past the texture's mips or layers.
    SubresourceOutOfRange,
    /// The backing memory could not be reserved.
    Memory(MemoryError),
}

impl From<MemoryError> for ImageError {
    fn from(error: MemoryError) -> Self {
        ImageError::Memory(error)
    }
}

/// Alignment and size granularity of texture allocations. Chosen to satisfy the
/// image alignment of every driver we target; a backend checks the real
/// requirement when it binds the image.
pub const TEXTURE_ALIGNMENT: u64 = 65536;

/// GPU memory holding image data.
#[derive(Debug, PartialEq, Eq)]
pub struct Texture {
    desc: TextureDesc,
    allocation: Allocation,
}

fn byte_size(desc: &TextureDesc) -> u64 {
    (0..desc.mip_levels)
        .map(|mip| {
            let w = u64::from((desc.width >> mip).max(1));
            let h = u64::from((desc.height >> mip).max(1));
            w * h * u64::from(desc.array_layers) * desc.format.bytes_per_texel()
        })
        .sum()
}

impl Texture {
    /// Allocates a texture from `memory`, sized by its texel count.
    pub fn new<M: GpuMemory>(memory: &mut M, desc: TextureDesc) -> Result<Self, ImageError> {
        Self::new_with_bytes(memory, desc, 0)
    }

    /// Allocates a texture from `memory` with at least `min_bytes` of storage. Use
    /// the backend's requirement (for example `Device::texture_bytes` on Vulkan)
    /// when the driver needs more than the texel count. The allocation is never
    /// smaller than the texel count.
    pub fn new_with_bytes<M: GpuMemory>(
        memory: &mut M,
        desc: TextureDesc,
        min_bytes: u64,
    ) -> Result<Self, ImageError> {
        if desc.width == 0 || desc.height == 0 {
            return Err(ImageError::ZeroExtent);
        }
        if desc.array_layers == 0 {
            return Err(ImageError::ZeroArrayLayers);
        }
        let max = full_mip_count(desc.width, desc.height);
        if desc.mip_levels == 0 || desc.mip_levels > max {
            return Err(ImageError::InvalidMipCount {
                requested: desc.mip_levels,
                max,
            });
        }
        let size = byte_size(&desc)
            .max(min_bytes)
            .next_multiple_of(TEXTURE_ALIGNMENT);
        let allocation = memory.allocate(size, TEXTURE_ALIGNMENT)?;
        Ok(Self { desc, allocation })
    }

    /// The texture description.
    pub const fn desc(&self) -> TextureDesc {
        self.desc
    }

    /// The memory backing the texture.
    pub const fn allocation(&self) -> Allocation {
        self.allocation
    }

    /// Releases the texture's memory.
    pub fn free<M: GpuMemory>(self, memory: &mut M) {
        memory.free(self.allocation);
    }

    /// Creates a view of a sub-range of mips and layers.
    ///
    /// # Errors
    /// Returns an error if the range is empty or extends past the texture.
    pub fn view(&self, range: SubresourceRange) -> Result<ImageView<'_>, ImageError> {
        if range.mip_count == 0 || range.layer_count == 0 {
            return Err(ImageError::EmptySubresourceRange);
        }
        let mip_end = range
            .base_mip
            .checked_add(range.mip_count)
            .ok_or(ImageError::SubresourceOutOfRange)?;
        let layer_end = range
            .base_layer
            .checked_add(range.layer_count)
            .ok_or(ImageError::SubresourceOutOfRange)?;
        if mip_end > self.desc.mip_levels || layer_end > self.desc.array_layers {
            return Err(ImageError::SubresourceOutOfRange);
        }
        Ok(ImageView {
            texture: self,
            range,
        })
    }
}

/// A contiguous range of mip levels and array layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SubresourceRange {
    /// First mip level.
    pub base_mip: u32,
    /// Number of mip levels.
    pub mip_count: u32,
    /// First array layer.
    pub base_layer: u32,
    /// Number of array layers.
    pub layer_count: u32,
}

/// A validated view into a [`Texture`]. It cannot outlive the texture.
#[derive(Debug, Clone, Copy)]
pub struct ImageView<'t> {
    texture: &'t Texture,
    range: SubresourceRange,
}

impl ImageView<'_> {
    /// The format of the underlying texture.
    pub const fn format(&self) -> Format {
        self.texture.desc.format
    }

    /// The texture this view refers to.
    pub const fn texture(&self) -> &Texture {
        self.texture
    }

    /// The viewed subresource range.
    pub const fn range(&self) -> SubresourceRange {
        self.range
    }

    /// Extent of the view's base mip level.
    pub const fn extent(&self) -> (u32, u32) {
        let width = self.texture.desc.width >> self.range.base_mip;
        let height = self.texture.desc.height >> self.range.base_mip;
        (
            if width == 0 { 1 } else { width },
            if height == 0 { 1 } else { height },
        )
    }
}

/// Filtering mode of a [`Sampler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Linear interpolation.
    Linear,
}

/// Addressing mode of a [`Sampler`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressMode {
    /// Coordinates outside [0, 1] clamp to the edge texel.
    ClampToEdge,
}

/// Sampling state. v1.0 supports only linear filtering with clamp-to-edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sampler {
    _private: (),
}

impl Sampler {
    /// The only sampler configuration in v1.0.
    pub const fn linear_clamp_to_edge() -> Self {
        Self { _private: () }
    }

    /// Filter used for magnification and minification.
    pub const fn filter(&self) -> Filter {
        Filter::Linear
    }

    /// Addressing mode on every axis.
    pub const fn address_mode(&self) -> AddressMode {
        AddressMode::ClampToEdge
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use memory::HostArena;

    fn desc(width: u32, height: u32, mips: u32) -> TextureDesc {
        TextureDesc {
            width,
            height,
            array_layers: 1,
            mip_levels: mips,
            format: Format::Rgba8Unorm,
        }
    }

    #[test]
    fn full_mip_chain_lengths() {
        assert_eq!(full_mip_count(1, 1), 1);
        assert_eq!(full_mip_count(256, 64), 9);
        assert_eq!(full_mip_count(0, 0), 0);
    }

    #[test]
    fn rejects_invalid_texture_descriptions() {
        let mut arena = HostArena::new(1 << 20);
        assert_eq!(
            Texture::new(&mut arena, desc(0, 4, 1)),
            Err(ImageError::ZeroExtent)
        );
        assert_eq!(
            Texture::new(&mut arena, desc(4, 4, 4)),
            Err(ImageError::InvalidMipCount {
                requested: 4,
                max: 3
            })
        );
        assert_eq!(
            Texture::new(&mut arena, desc(4, 4, 0)),
            Err(ImageError::InvalidMipCount {
                requested: 0,
                max: 3
            })
        );
    }

    #[test]
    fn texture_reserves_full_mip_chain() {
        let mut arena = HostArena::new(1 << 16);
        let texture = Texture::new(&mut arena, desc(4, 4, 3)).unwrap();
        // 4x4 + 2x2 + 1x1 texels at 4 bytes each is 84 bytes, rounded up to the
        // texture granularity.
        assert_eq!(texture.allocation().size(), TEXTURE_ALIGNMENT);
    }

    #[test]
    fn view_accepts_valid_ranges_and_rejects_invalid_ones() {
        let mut arena = HostArena::new(1 << 16);
        let texture = Texture::new(&mut arena, desc(8, 8, 4)).unwrap();

        let ok = texture
            .view(SubresourceRange {
                base_mip: 1,
                mip_count: 3,
                base_layer: 0,
                layer_count: 1,
            })
            .unwrap();
        assert_eq!(ok.extent(), (4, 4));
        assert_eq!(ok.format(), Format::Rgba8Unorm);

        let past_mips = SubresourceRange {
            base_mip: 1,
            mip_count: 4,
            base_layer: 0,
            layer_count: 1,
        };
        assert_eq!(
            texture.view(past_mips).err(),
            Some(ImageError::SubresourceOutOfRange)
        );

        let past_layers = SubresourceRange {
            base_mip: 0,
            mip_count: 1,
            base_layer: 0,
            layer_count: 2,
        };
        assert_eq!(
            texture.view(past_layers).err(),
            Some(ImageError::SubresourceOutOfRange)
        );

        let empty = SubresourceRange {
            base_mip: 0,
            mip_count: 0,
            base_layer: 0,
            layer_count: 1,
        };
        assert_eq!(
            texture.view(empty).err(),
            Some(ImageError::EmptySubresourceRange)
        );

        let overflow = SubresourceRange {
            base_mip: u32::MAX,
            mip_count: 2,
            base_layer: 0,
            layer_count: 1,
        };
        assert_eq!(
            texture.view(overflow).err(),
            Some(ImageError::SubresourceOutOfRange)
        );
    }

    #[test]
    fn sampler_is_linear_clamp_only() {
        let sampler = Sampler::linear_clamp_to_edge();
        assert_eq!(sampler.filter(), Filter::Linear);
        assert_eq!(sampler.address_mode(), AddressMode::ClampToEdge);
    }
}
