// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Lit cube: Lambert shading from one directional light, with ambient and a shadow
// map. Set 0 binding 0 (b0) holds the view-projection matrix, the model matrix, the
// light's view-projection matrix, the direction towards the light (xyz) and the light
// colour times intensity (xyz). Set 1 holds the shadow map (t1) and sampler (s2).
// The face normal is recovered from the local position: each face of the unit-sized
// cube has the axis of its largest component as its normal.
// Compiled with dxc for DXIL and for SPIR-V (`-spirv`).
cbuffer Camera : register(b0) {
    float4x4 mvp;
    float4x4 model;
    float4x4 light_vp;
    float4 to_light;
    float4 light_color;
};
Texture2D<float> shadow_map : register(t1);
SamplerState shadow_sampler : register(s2);

struct VSInput {
    float3 pos : TEXCOORD0;
    float2 uv : TEXCOORD1;
};
struct VSOutput {
    float4 pos : SV_Position;
    float3 normal : TEXCOORD0;
    float4 light_pos : TEXCOORD1;
};
VSOutput main_vs(VSInput input) {
    VSOutput output;
    float4 world = mul(model, float4(input.pos, 1.0));
    output.pos = mul(mvp, float4(input.pos, 1.0));
    float3 a = abs(input.pos);
    float3 local_normal;
    if (a.x >= a.y && a.x >= a.z) {
        local_normal = float3(sign(input.pos.x), 0.0, 0.0);
    } else if (a.y >= a.z) {
        local_normal = float3(0.0, sign(input.pos.y), 0.0);
    } else {
        local_normal = float3(0.0, 0.0, sign(input.pos.z));
    }
    output.normal = mul((float3x3)model, local_normal);
    output.light_pos = mul(light_vp, world);
    return output;
}

float4 main_ps(VSOutput input) : SV_Target0 {
    float3 n = normalize(input.normal);
    float3 l = normalize(to_light.xyz);
    float diff = max(dot(n, l), 0.0);

    // 1 where the point is lit: its depth from the light is nearer than the stored depth.
    float shadow = 1.0;
    float3 p = input.light_pos.xyz / input.light_pos.w;
    float2 uv = float2(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5);
    if (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0 && p.z <= 1.0) {
        float stored = shadow_map.SampleLevel(shadow_sampler, uv, 0.0);
        shadow = (p.z - 0.0025 < stored) ? 1.0 : 0.0;
    }

    // Ambient is 0.2 on the default light, as before.
    float3 base = float3(0.2, 0.6, 1.0);
    float3 lit = light_color.rgb * (diff * shadow) + float3(0.2, 0.2, 0.2);
    return float4(base * lit, 1.0);
}
