// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Cube vertex stage: 3D position and uv. Uniform camera at b0 (set 0). The
// fragment stage is shared with the textured quad (textured.hlsl, main_ps).
cbuffer Camera : register(b0) {
    float4x4 mvp;
};

struct VSInput {
    float3 pos : TEXCOORD0;
    float2 uv : TEXCOORD1;
};
struct VSOutput {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};
VSOutput main_vs(VSInput input) {
    VSOutput output;
    output.pos = mul(mvp, float4(input.pos, 1.0));
    output.uv = input.uv;
    return output;
}
