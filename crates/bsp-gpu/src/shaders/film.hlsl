// A film, a picture or a video laid over another picture, in the size it stands there: scaled, in the
// colours of its own stream, its corners round, premultiplied RGBA. The design is in bsp-gpu's film.rs;
// the constant layout matches `constants` there.
//
// One thread per pixel. Built twice, so both write the same words: with INTO_BUFFER into a layer's
// place in the composer's buffer, else into a texture.

Texture2D<float4> luma_or_packed : register(t0);
Texture2D<float4> chroma_pairs : register(t1);
SamplerState smooth : register(s0);
#ifdef INTO_BUFFER
RWByteAddressBuffer pixels : register(u0);
#else
RWTexture2D<uint> pixels : register(u0);
#endif

#define PLANAR 0
#define CR_CB_LUMA 1
#define CB_LUMA_CR 2
#define COLOURS 3

cbuffer Params : register(b0)
{
    uint2 size;         // what is written, in pixels
    uint at;            // where its first word stands in the buffer, in bytes
    uint kind;
    float2 corner;      // where the film begins, in pixels of what is written
    float2 span;        // and how large it stands there
    float2 part;        // how much of the texture the film's picture covers
    float radius;       // of the corners, in pixels
    float code;         // what a view's value times gives the code: 255 for eight bits
    float4 range;       // luma's black and span, chroma's grey and span, in codes
    float4 weights;     // red from Cr, green from Cb and from Cr, blue from Cb
    uint2 taps;         // of luma or of colours, across and down
    uint2 chroma_taps;
};

// How much of the pixel around `centre` the film covers.
float covered(float2 centre)
{
    float2 half_span = span / 2.0;
    float2 out_of = abs(centre - corner - half_span) - (half_span - radius);
    float past = length(max(out_of, 0.0)) + min(max(out_of.x, out_of.y), 0.0) - radius;
    return saturate(0.5 - past);
}

// The mean of the film between two places, each a share of its sides. The card's own smoothing reads
// up to two texels an axis at once, so every texel counts with half as many reads.
float4 mean(Texture2D<float4> from, float2 first, float2 last, uint2 count)
{
    float2 stride = (last - first) / float2(count);
    float4 sum = 0.0;
    [loop] for (uint y = 0; y < count.y; ++y)
    {
        [loop] for (uint x = 0; x < count.x; ++x)
        {
            float2 place = first + (float2(x, y) + 0.5) * stride;
            sum += from.SampleLevel(smooth, place * part, 0.0);
        }
    }
    return sum / float(count.x * count.y);
}

float4 colour(float2 first, float2 last)
{
    float4 own = mean(luma_or_packed, first, last, taps);
    if (kind == COLOURS)
    {
        return own;
    }
    float3 yuv = kind == CR_CB_LUMA ? own.bgr : own.grb;
    if (kind == PLANAR)
    {
        yuv = float3(own.r, mean(chroma_pairs, first, last, chroma_taps).rg);
    }
    yuv = (yuv * code - range.xzz) / range.yww;
    float3 rgb = float3(
        yuv.x + weights.x * yuv.z,
        yuv.x - weights.y * yuv.y - weights.z * yuv.z,
        yuv.x + weights.w * yuv.y);
    return float4(saturate(rgb), 1.0);
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= size))
    {
        return;
    }
    float2 pixel = float2(id.xy);
    float share = covered(pixel + 0.5);
    uint word = 0;
    if (share > 0.0)
    {
        // A pixel the film's edge runs through shows only the film.
        float2 first = saturate((pixel - corner) / span);
        float2 last = saturate((pixel + 1.0 - corner) / span);
        uint4 codes = uint4(saturate(colour(first, last) * share) * 255.0 + 0.5);
        word = codes.r | codes.g << 8 | codes.b << 16 | codes.a << 24;
    }
#ifdef INTO_BUFFER
    pixels.Store(at + (id.y * size.x + id.x) * 4, word);
#else
    pixels[id.xy] = word;
#endif
}
