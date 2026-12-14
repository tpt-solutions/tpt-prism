#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
layout(location = 0) in vec2 in_pos;
layout(location = 1) in vec3 in_color;
layout(location = 0) out vec3 frag_color;
void main() {
    gl_Position = vec4(in_pos, 0.0, 1.0);
    frag_color = in_color;
}
