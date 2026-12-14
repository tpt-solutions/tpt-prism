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
