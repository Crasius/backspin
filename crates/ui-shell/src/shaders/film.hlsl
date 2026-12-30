// A decoded picture as RGB, with its clip's own matrix and range. One triangle covers the target.
// Compiled to `bytecode/`; see `shaders.rs` after a change.

cbuffer Colours : register(b0) {
    // Luma black, luma range, chroma centre, chroma range, in code values.
    float4 range;
    // R from V, G from U, G from V, B from U.
    float4 weights;
    // What a texture's value times gives the code value: 255 for eight bits.
    float code;
    // Which channels hold the samples: 0 luma alone and chroma in a plane of its own, 1 Cr Cb Y
    // (AYUV), 2 Cb Y Cr (Y410).
    int order;
    // How much of the texture the picture covers: its sides are even.
    float2 part;
};
Texture2D picture : register(t0);
Texture2D chroma : register(t1);
SamplerState filtered : register(s0);

struct Corner {
    float4 at : SV_Position;
    float2 uv : TEXCOORD0;
};

Corner screen(uint id : SV_VertexID) {
    Corner made;
    float2 corner = float2((id << 1) & 2, id & 2);
    made.uv = corner * part;
    made.at = float4(corner * float2(2, -2) + float2(-1, 1), 0, 1);
    return made;
}

float4 film(Corner of) : SV_Target {
    float4 read = picture.Sample(filtered, of.uv);
    float3 yuv;
    if (order == 0) {
        yuv = float3(read.r, chroma.Sample(filtered, of.uv).rg);
    } else if (order == 1) {
        yuv = read.bgr;
    } else {
        yuv = read.grb;
    }
    yuv = (yuv * code - range.xzz) / range.yww;
    float3 rgb = float3(
        yuv.x + weights.x * yuv.z,
        yuv.x - weights.y * yuv.y - weights.z * yuv.z,
        yuv.x + weights.w * yuv.y);
    return float4(rgb, 1);
}
