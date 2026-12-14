#version 450
// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Set 1: texture (binding 1) and sampler (binding 2).
layout(set = 1, binding = 1) uniform texture2D tex;
layout(set = 1, binding = 2) uniform sampler samp;
layout(location = 0) in vec2 frag_uv;
layout(location = 0) out vec4 out_color;
void main() {
    out_color = texture(sampler2D(tex, samp), frag_uv);
}
