// The interface: egui's textured triangles, their colours multiplied in gamma space, as egui
// expects them. Compiled to `bytecode/`; see `shaders.rs` after a change.

cbuffer Canvas : register(b0) {
    float2 size;  // in points
    float2 unused;
};
Texture2D picture : register(t0);
SamplerState filtered : register(s0);

struct Corner {
    float4 at : SV_Position;
    float4 color : COLOR0;
    float2 uv : TEXCOORD0;
};

Corner corner(float2 pos : POSITION, float2 uv : TEXCOORD0, float4 color : COLOR0) {
    Corner made;
    made.at = float4(2 * pos.x / size.x - 1, 1 - 2 * pos.y / size.y, 0, 1);
    made.color = color;
    made.uv = uv;
    return made;
}

// A little noise against bands in gradients, as egui's own painters add it: at most half a step of
// the 8 bits less a rest, so a plain colour stays as it is (Jimenez 2014, interleaved gradient
// noise). It lifts none above its alpha: with more colour than alpha the desktop would add light to the
// film below, a sparkle around each glyph. egui makes such colours itself, to add light, and they stay.
float4 dithered(float4 color, float2 at) {
    float noise = frac(52.9829189 * frac(0.06711056 * at.x + 0.00583715 * at.y));
    float3 rgb = color.rgb + (noise - 0.5) * 0.95 / 255;
    return float4(min(rgb, max(color.rgb, color.a)), color.a);
}

float4 window(Corner of) : SV_Target {
    return dithered(of.color * picture.Sample(filtered, of.uv), of.at.xy);
}

// For the pictures of the tests: no noise, and the linear filter done here, because each card and
// Windows' software renderer round their own a little differently.
float4 exact(Corner of) : SV_Target {
    int2 last;
    picture.GetDimensions(last.x, last.y);
    last -= 1;
    float2 at = of.uv * (last + 1) - 0.5;
    float2 part = frac(at);
    int2 low = (int2)floor(at);
    float4 top_left = picture.Load(int3(clamp(low, 0, last), 0));
    float4 top_right = picture.Load(int3(clamp(low + int2(1, 0), 0, last), 0));
    float4 bottom_left = picture.Load(int3(clamp(low + int2(0, 1), 0, last), 0));
    float4 bottom_right = picture.Load(int3(clamp(low + int2(1, 1), 0, last), 0));
    float4 top = lerp(top_left, top_right, part.x);
    float4 bottom = lerp(bottom_left, bottom_right, part.x);
    return of.color * lerp(top, bottom, part.y);
}
