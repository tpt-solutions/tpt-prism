#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Lit cube fragment stage, the GLSL twin of lit_cube.hlsl. Reads the light from set 0,
// binding 0 and the shadow map from set 1 (binding 1 texture, binding 2 sampler).
layout(set = 0, binding = 0) uniform Camera {
    mat4 mvp;
    mat4 model;
    mat4 light_vp;
    vec4 to_light;
    vec4 light_color;
} camera;
layout(set = 1, binding = 1) uniform texture2D shadow_map;
layout(set = 1, binding = 2) uniform sampler shadow_sampler;
layout(location = 0) in vec3 frag_normal;
layout(location = 1) in vec4 frag_light_pos;
layout(location = 0) out vec4 out_color;
void main() {
    vec3 n = normalize(frag_normal);
    vec3 l = normalize(camera.to_light.xyz);
    float diff = max(dot(n, l), 0.0);
    float shadow = 1.0;
    vec3 p = frag_light_pos.xyz / frag_light_pos.w;
    vec2 uv = vec2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    if (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && p.z <= 1.0) {
        float stored = texture(sampler2D(shadow_map, shadow_sampler), uv).r;
        shadow = (p.z - 0.0025 < stored) ? 1.0 : 0.0;
    }
    vec3 base = vec3(0.2, 0.6, 1.0);
    vec3 lit = camera.light_color.rgb * (diff * shadow) + vec3(0.2);
    out_color = vec4(base * lit, 1.0);
}
