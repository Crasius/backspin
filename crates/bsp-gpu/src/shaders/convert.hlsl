// A capture (BGRA8, or FP16 scRGB tone-mapped to SDR by tone_map.hlsl, which is prepended) to
// NV12, or to AYUV with FULL_CHROMA defined, BT.709 limited range, with scaling. The design is in
// bsp-gpu's convert.rs; the constant layout matches `constants()` there.
//
// One thread per 2x2 block of output pixels. NV12: four luma samples and the chroma of their
// mean. AYUV: luma and chroma of each of the four.

Texture2D<float4> source : register(t0);
SamplerState linear_clamp : register(s0);
#ifdef FULL_CHROMA
// The AYUV texture through an R8G8B8A8_UNORM view: R is Cr, G is Cb, B is luma, A is alpha.
RWTexture2D<unorm float4> packed_plane : register(u0);
#else
RWTexture2D<unorm float> luma_plane : register(u0);
RWTexture2D<unorm float2> chroma_plane : register(u1);
#endif

cbuffer Params : register(b0)
{
    uint2 dst_size;       // output pixels, even
    uint2 src_size;       // source texels
    float2 scale;         // source pixels per output pixel
    float2 inv_surface;   // 1 / the whole texture's size, for normalised sample positions
    uint2 taps;           // bilinear taps per output pixel and axis
    uint direct;          // 1: read texels 1:1 (native or cropped), no filtering
    uint unused;
    float4 tone;          // tone_map.hlsl's levels; x is 0 for a BGRA8 source
    uint2 picture_at;     // where the picture begins in the output, even
    uint2 picture_size;   // its output pixels, even; black around it
};

// BT.709 luma weights (Kr, Kg, Kb); the chroma divisors are 2 (1 - Kb) and 2 (1 - Kr).
static const float3 LUMA_WEIGHTS = float3(0.2126, 0.7152, 0.0722);

// The source's colour at the picture's pixel p.
float3 source_rgb(uint2 p)
{
    float3 rgb = float3(0.0, 0.0, 0.0);
    if (direct != 0)
    {
        rgb = finite_rgb(source.Load(int3(int2(p), 0)).rgb);
    }
    else
    {
        // Taps spread evenly over the pixel's footprint [p * scale, (p + 1) * scale).
        float2 start = float2(p) * scale;
        float2 step = scale / float2(taps);
        // The texture may go on past the picture: no tap mixes in what lies there.
        float2 last = float2(src_size) - 0.5;
        [loop] for (uint j = 0; j < taps.y; ++j)
        {
            [loop] for (uint i = 0; i < taps.x; ++i)
            {
                float2 at = start + (float2(i, j) + 0.5) * step;
                rgb += finite_rgb(source.SampleLevel(linear_clamp, min(at, last) * inv_surface, 0.0).rgb);
            }
        }
        rgb /= float(taps.x * taps.y);
    }
    // FP16: the taps are averaged in linear light, then the mean is tone-mapped once. A broken
    // texel's tap counts as black (finite_rgb); a BGRA8 texel is always finite and unchanged.
    return sdr_rgb(rgb, tone);
}

// Limited range: luma 16 to 235, chroma 16 to 240 around 128, as 8-bit codes over 255.
float luma_code(float3 rgb)
{
    return (16.0 + 219.0 * dot(rgb, LUMA_WEIGHTS)) / 255.0;
}

float2 chroma_code(float3 rgb)
{
    float y = dot(rgb, LUMA_WEIGHTS);
    float cb = 128.0 + 224.0 * (rgb.b - y) / 1.8556;
    float cr = 128.0 + 224.0 * (rgb.r - y) / 1.5748;
    return float2(cb, cr) / 255.0;
}

// One AYUV pixel: Cr, Cb, luma and an opaque alpha.
float4 packed_code(float3 rgb)
{
    float2 chroma = chroma_code(rgb);
    return float4(chroma.y, chroma.x, luma_code(rgb), 1.0);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    uint2 p = id.xy * 2;
    if (p.x >= dst_size.x || p.y >= dst_size.y)
    {
        return;
    }
    // A block lies in the picture or in a bar as a whole. Before the picture this wraps around.
    uint2 q = p - picture_at;
    float3 a = float3(0.0, 0.0, 0.0);
    float3 b = a;
    float3 c = a;
    float3 d = a;
    [branch] if (all(q < picture_size))
    {
        a = source_rgb(q);
        b = source_rgb(q + uint2(1, 0));
        c = source_rgb(q + uint2(0, 1));
        d = source_rgb(q + uint2(1, 1));
    }
#ifdef FULL_CHROMA
    packed_plane[p] = packed_code(a);
    packed_plane[p + uint2(1, 0)] = packed_code(b);
    packed_plane[p + uint2(0, 1)] = packed_code(c);
    packed_plane[p + uint2(1, 1)] = packed_code(d);
#else
    luma_plane[p] = luma_code(a);
    luma_plane[p + uint2(1, 0)] = luma_code(b);
    luma_plane[p + uint2(0, 1)] = luma_code(c);
    luma_plane[p + uint2(1, 1)] = luma_code(d);
    // Chroma sits at the centre of the 2x2 block: the mean of its four pixels.
    chroma_plane[id.xy] = chroma_code((a + b + c + d) * 0.25);
#endif
}
