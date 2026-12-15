// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Sprite: textured quads with a per-vertex tint, drawn in screen pixels.
// Set 0: the screen projection (b0). Set 1: the atlas texture (t1) and sampler (s2).
// The output is straight-alpha; the pipeline blends it with SourceOver.
cbuffer Camera : register(b0) {
    float4x4 view_proj;
};
Texture2D atlas : register(t1);
SamplerState atlas_sampler : register(s2);

struct VSInput {
    float2 pos : TEXCOORD0;
    float2 uv : TEXCOORD1;
    float4 color : TEXCOORD2;
};
struct VSOutput {
    float4 pos : SV_Position;
    float2 uv : TEXCOORD0;
    float4 color : TEXCOORD1;
};
VSOutput main_vs(VSInput input) {
    VSOutput output;
    output.pos = mul(view_proj, float4(input.pos, 0.0, 1.0));
    output.uv = input.uv;
    output.color = input.color;
    return output;
}
float4 main_ps(VSOutput input) : SV_Target0 {
    return atlas.Sample(atlas_sampler, input.uv) * input.color;
}
