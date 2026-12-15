// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 TPT Solutions

//! Pre-compiled shaders, embedded with `include_bytes!`.
//!
//! Sources live in `shaders/src/`. The binaries in `shaders/compiled/` are
//! produced offline with `glslangValidator` (SPIR-V) and `dxc` (DXIL). See
//! `CONTRIBUTING.md`. Metal (MSL) binaries need Xcode and are not built yet, so
//! `msl` is empty for every shader here.

use tpt_prism_pipeline::Shader;

/// Colour triangle, vertex stage. Attributes: `vec2` position at location 0,
/// `vec3` colour at location 1.
pub const TRIANGLE_VERTEX: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/triangle.vert.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/triangle.vs.dxil"),
};

/// Colour triangle, fragment stage.
pub const TRIANGLE_FRAGMENT: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/triangle.frag.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/triangle.ps.dxil"),
};

/// Textured quad, vertex stage. Uniform camera at set 0 binding 0. Attributes:
/// `vec2` position at location 0, `vec2` uv at location 1.
pub const TEXTURED_VERTEX: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/textured.vert.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/textured.vs.dxil"),
};

/// Cube, vertex stage. Uniform camera at set 0 binding 0. Attributes: `vec3`
/// position at location 0, `vec2` uv at location 1.
pub const CUBE_VERTEX: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/cube.vert.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/cube.vs.dxil"),
};

/// Textured quad, fragment stage. Texture at set 1 binding 1, sampler at set 1
/// binding 2.
pub const TEXTURED_FRAGMENT: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/textured.frag.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/textured.ps.dxil"),
};

/// Lit cube, vertex stage. Set 0, binding 0 holds the view-projection matrix and
/// the model matrix (two `mat4`, 128 bytes). Attributes: `vec3` position at
/// location 0, `vec2` uv at location 1. Source: `shaders/src/lit_cube.hlsl`.
///
/// `spirv` is compiled from `shaders/src/lit_cube.vert` with `glslangValidator -V`
/// (Vulkan SDK 1.4.363.0). The DXIL is built from the HLSL twin and used by DX12.
pub const LIT_CUBE_VERTEX: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/lit_cube.vert.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/lit_cube.vs.dxil"),
};

/// Lit cube, fragment stage: Lambert shading with the wgpu cube's light and colour.
/// Source: `shaders/src/lit_cube.hlsl`.
pub const LIT_CUBE_FRAGMENT: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/lit_cube.frag.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/lit_cube.ps.dxil"),
};

/// Sprite, vertex stage. Set 0 holds the screen projection (binding 0). Attributes:
/// `vec2` position at location 0, `vec2` uv at location 1, `vec4` tint at location 2.
/// Source: `shaders/src/sprite.hlsl`. `spirv` is compiled from `shaders/src/sprite.vert`;
/// see [`LIT_CUBE_VERTEX`].
pub const SPRITE_VERTEX: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/sprite.vert.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/sprite.vs.dxil"),
};

/// Sprite, fragment stage: atlas sample times the tint. Set 1 holds the atlas
/// (binding 1) and sampler (binding 2). Source: `shaders/src/sprite.hlsl`.
pub const SPRITE_FRAGMENT: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/sprite.frag.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/sprite.ps.dxil"),
};

/// Shadow map, vertex stage: the scene's depth from the light. Set 0 holds the
/// `Camera` block (only `light_vp` and `model` are read). Source: `shaders/src/shadow.hlsl`.
pub const SHADOW_VERTEX: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/shadow.vert.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/shadow.vs.dxil"),
};

/// Shadow map, fragment stage: empty, because the pass writes depth only.
pub const SHADOW_FRAGMENT: Shader = Shader {
    spirv: include_bytes!("../../../shaders/compiled/shadow.frag.spv"),
    msl: &[],
    dxil: include_bytes!("../../../shaders/compiled/shadow.ps.dxil"),
};
