# Changelog

All notable changes to this crate are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). The workspace changelog
is at [CHANGELOG.md](https://github.com/tpt-solutions/tpt-prism/blob/master/CHANGELOG.md).

## [Unreleased]

### Added

- `GpuMemory` trait and `HostArena` host-side allocator.
- `RangeAllocator` sub-allocator, with a Kani proof of non-overlap.
- `StorageBuffer` and `upload`, with `requires!` and `ensures!` contracts.
- `Texture` with mip chains and array layers, and `ImageView` over a validated `SubresourceRange`.
- `Sampler` with linear filtering and clamp-to-edge addressing.
- `UniformBuffer` (256-byte aligned) and column-major `Mat4` with right-handed perspective (depth in [0, 1]), `translation`, `rotation_x` and `rotation_y`.
- `Format` with `Depth32Float` and `Depth24UnormStencil8`.
- `Format::Rgba32Float`, a 16-byte-per-texel float colour format.
- `Texture::new_with_bytes`, which allocates at least a backend-supplied byte size.

### Changed

- Texture allocations are rounded to the texture granularity; uniform sizes to 256 bytes.
- Texture allocations are never smaller than the texel count, even when a backend asks for less.
