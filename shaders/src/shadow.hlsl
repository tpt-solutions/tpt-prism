// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Shadow map pass: depth only, from the light. The same Camera block as lit_cube.hlsl
// (set 0, binding 0); only light_vp and model are read.
cbuffer Camera : register(b0) {
    float4x4 mvp;
    float4x4 model;
    float4x4 light_vp;
    float4 to_light;
    float4 light_color;
};

struct VSInput {
    float3 pos : TEXCOORD0;
    float2 uv : TEXCOORD1;
};

float4 main_vs(VSInput input) : SV_Position {
    return mul(light_vp, mul(model, float4(input.pos, 1.0)));
}

void main_ps() {
}
