#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Lit cube vertex stage, the GLSL twin of lit_cube.hlsl. Set 0, binding 0 holds the
// view-projection matrix, the model matrix, the light's view-projection matrix, the
// direction towards the light and the light colour. Compile with glslangValidator.
layout(set = 0, binding = 0) uniform Camera {
    mat4 mvp;
    mat4 model;
    mat4 light_vp;
    vec4 to_light;
    vec4 light_color;
} camera;
layout(location = 0) in vec3 in_pos;
layout(location = 1) in vec2 in_uv;
layout(location = 0) out vec3 frag_normal;
layout(location = 1) out vec4 frag_light_pos;
void main() {
    gl_Position = camera.mvp * vec4(in_pos, 1.0);
    vec3 a = abs(in_pos);
    vec3 local_normal;
    if (a.x >= a.y && a.x >= a.z) {
        local_normal = vec3(sign(in_pos.x), 0.0, 0.0);
    } else if (a.y >= a.z) {
        local_normal = vec3(0.0, sign(in_pos.y), 0.0);
    } else {
        local_normal = vec3(0.0, 0.0, sign(in_pos.z));
    }
    frag_normal = mat3(camera.model) * local_normal;
    frag_light_pos = camera.light_vp * (camera.model * vec4(in_pos, 1.0));
}
