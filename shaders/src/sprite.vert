#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Sprite vertex stage, the GLSL twin of sprite.hlsl. Compile with glslangValidator.
layout(set = 0, binding = 0) uniform Camera {
    mat4 view_proj;
} camera;
layout(location = 0) in vec2 in_pos;
layout(location = 1) in vec2 in_uv;
layout(location = 2) in vec4 in_color;
layout(location = 0) out vec2 frag_uv;
layout(location = 1) out vec4 frag_color;
void main() {
    gl_Position = camera.view_proj * vec4(in_pos, 0.0, 1.0);
    frag_uv = in_uv;
    frag_color = in_color;
}
