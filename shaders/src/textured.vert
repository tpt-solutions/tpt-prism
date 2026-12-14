#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Set 0: camera uniform (binding 0). Vertex attributes: position, uv.
layout(set = 0, binding = 0) uniform Camera {
    mat4 mvp;
} camera;
layout(location = 0) in vec2 in_pos;
layout(location = 1) in vec2 in_uv;
layout(location = 0) out vec2 frag_uv;
void main() {
    gl_Position = camera.mvp * vec4(in_pos, 0.0, 1.0);
    frag_uv = in_uv;
}
