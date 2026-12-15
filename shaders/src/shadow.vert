#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Shadow map vertex stage, the GLSL twin of shadow.hlsl.
layout(set = 0, binding = 0) uniform Camera {
    mat4 mvp;
    mat4 model;
    mat4 light_vp;
    vec4 to_light;
    vec4 light_color;
} camera;
layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec2 in_uv;
void main() {
    gl_Position = camera.light_vp * (camera.model * vec4(in_pos, 1.0));
}
