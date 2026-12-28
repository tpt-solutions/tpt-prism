# tpt-prism-image

Textures, image views, samplers, uniform buffers and the interim GPU memory allocator for
[tpt-prism](https://github.com/tpt-solutions/tpt-prism).

## What it provides

- **`GpuMemory`** trait: allocate, free, map and report bounds. Implemented by
  `HostArena` (host-side, used by tests and the interim allocator). `tpt-matrix` will
  implement it later.
- **`RangeAllocator`**: a sub-allocator that keeps live ranges sorted and pairwise
  disjoint. Its non-overlap property is proved with Kani.
- **`StorageBuffer`** and **`upload`**: reserve a buffer with an alignment and copy bytes
  into it. `upload` checks bounds and alignment with contracts.
- **`Texture`** and **`ImageView`**: textures with mip chains and array layers. A view is
  created over a validated `SubresourceRange`, so an out-of-range mip or layer is rejected
  when the view is made, not later. `Texture::new_with_bytes` takes a minimum allocation
  size, for when the backend's driver needs more than the texel count.
- **`Format`**: 8-bit RGBA and BGRA (unorm and sRGB), `Rgba16Float`, `Rgba32Float` (16 bytes
  per texel), and the depth formats `Depth32Float` and `Depth24UnormStencil8`.
- **`Sampler`**: linear filtering with clamp-to-edge addressing.
- **`UniformBuffer`** and **`Mat4`**: 256-byte aligned uniform storage, and a column-major
  matrix with right-handed perspective (depth in `[0, 1]`) and rotation helpers.

## Example

```rust
use tpt_prism_image::memory::{upload, HostArena, StorageBuffer};
use tpt_prism_image::{Format, SubresourceRange, Texture, TextureDesc};

let mut memory = HostArena::new(1 << 20);

// A 16-byte vertex buffer, uploaded at offset 0.
let vertices = StorageBuffer::new(&mut memory, 16, 4).unwrap();
upload(&mut memory, &vertices, 0, &[0u8; 16]).unwrap();

// A 4 x 4 RGBA8 texture with one mip level, viewed over its full range.
let texture = Texture::new(
    &mut memory,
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
assert_eq!(view.format(), Format::Rgba8Unorm);
```

## Status

The allocator is interim. It is host-side and does not manage device memory. Texture
upload through a backend is in `tpt-prism-gpu`. Mip-chain uploads are not yet supported
on DX12.


## Licence

Dual-licensed under either of

- [MIT licence](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-MIT)
- [Apache licence, version 2.0](https://github.com/tpt-solutions/tpt-prism/blob/master/LICENSE-APACHE)

at your option. Copyright (c) 2026 TPT Solutions.
