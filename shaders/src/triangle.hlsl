// Copyright (c) 2026 TPT Solutions
// SPDX-License-Identifier: MIT OR Apache-2.0
// Attributes use TEXCOORD<location> so the DX12 input layout matches the
// SPIR-V locations used by the Vulkan build of the same shader.
struct VSInput {
    float2 pos : TEXCOORD0;
    float3 color : TEXCOORD1;
};
struct VSOutput {
    float4 pos : SV_Position;
    float3 color : COLOR0;
};
VSOutput main_vs(VSInput input) {
    VSOutput output;
    output.pos = float4(input.pos, 0.0, 1.0);
    output.color = input.color;
    return output;
}
float4 main_ps(VSOutput input) : SV_Target0 {
    return float4(input.color, 1.0);
}
