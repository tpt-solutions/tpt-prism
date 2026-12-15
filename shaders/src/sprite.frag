#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Sprite fragment stage, the GLSL twin of sprite.hlsl. Set 1: atlas (binding 1) and sampler (binding 2).
layout(set = 1, binding = 1) uniform texture2D atlas;
layout(set = 1, binding = 2) uniform sampler atlas_sampler;
layout(location = 0) in vec2 frag_uv;
layout(location = 1) in vec4 frag_color;
layout(location = 0) out vec4 out_color;
void main() {
    out_color = texture(sampler2D(atlas, atlas_sampler), frag_uv) * frag_color;
}
