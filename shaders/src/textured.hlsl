// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Register numbers equal the bind group binding numbers used by the Vulkan
// build: uniform = b0 (set 0), texture = t1 and sampler = s2 (set 1).
cbuffer Camera : register(b0) {
    float4x4 mvp;
};
Texture2D tex : register(t1);
SamplerState samp : register(s2);

struct VSInput {
    float2 pos : TEXCOORD0;
    float2 uv : TEXCOORD1;
};
struct VSOutput {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
};
VSOutput main_vs(VSInput input) {
    VSOutput output;
    output.pos = mul(mvp, float4(input.pos, 0.0, 1.0));
    output.uv = input.uv;
    return output;
}
float4 main_ps(VSOutput input) : SV_Target0 {
    return tex.Sample(samp, input.uv);
}
