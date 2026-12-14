#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Cube vertex stage: 3D position and uv. Set 0: camera uniform (binding 0).
// The fragment stage is shared with the textured quad (textured.frag).
layout(set = 0, binding = 0) uniform Camera {
    mat4 mvp;
} camera;
layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec2 in_uv;
layout(location = 0) out vec2 frag_uv;
void main() {
    gl_Position = camera.mvp * vec4(in_pos, 1.0);
    frag_uv = in_uv;
}
