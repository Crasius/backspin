// A decoded picture as a small RGBA one: every output pixel is the mean of its box of the source,
// luma and chroma each from its own plane, then converted to RGB. The design is in bsp-gpu's
// shrink.rs; the constant layout matches `constants` there.

Texture2D<float4> luma_or_packed : register(t0);
Texture2D<float4> chroma_pairs : register(t1);
RWByteAddressBuffer pixels : register(u0);  // one word a pixel, rows without padding

cbuffer Params : register(b0)
{
    uint2 size;         // output pixels
    uint2 luma_size;    // the shown part of the source
    uint2 chroma_size;
    uint kind;          // 0: two planes, 1: AYUV, 2: Y410
    float code;         // a view's value to the plane's whole number
    float to_eight;     // and from there to a step of 8 bits
    float kr;           // the matrix's weights of red and blue
    float kb;
    uint is_full_range;
};

uint whole(float value)
{
    return uint(value * code + 0.5);
}

// The source pixels behind output pixel `at` of `count` along one side, at least one.
uint2 span(uint at, uint count, uint side)
{
    uint start = at * side / count;
    return uint2(start, min(max((at + 1) * side / count, start + 1), side));
}

/// Adds the sum of a row to a total of two words, the low one first: one word does not hold the sum of a
/// large picture in 16 bits.
void add(inout uint2 total, uint row)
{
    total.x += row;
    total.y += total.x < row ? 1 : 0;
}

float as_float(uint2 total)
{
    return float(total.y) * 4294967296.0 + float(total.x);
}

float mean_luma(uint2 at)
{
    uint2 across = span(at.x, size.x, luma_size.x);
    uint2 down = span(at.y, size.y, luma_size.y);
    uint2 sum = uint2(0, 0);
    [loop] for (uint y = down.x; y < down.y; ++y)
    {
        uint row = 0;
        [loop] for (uint x = across.x; x < across.y; ++x)
        {
            float4 value = luma_or_packed.Load(int3(x, y, 0));
            row += whole(kind == 0 ? value.r : kind == 1 ? value.b : value.g);
        }
        add(sum, row);
    }
    return as_float(sum) / float((across.y - across.x) * (down.y - down.x)) * to_eight;
}

float2 mean_chroma(uint2 at)
{
    uint2 across = span(at.x, size.x, chroma_size.x);
    uint2 down = span(at.y, size.y, chroma_size.y);
    uint2 first = uint2(0, 0);
    uint2 second = uint2(0, 0);
    [loop] for (uint y = down.x; y < down.y; ++y)
    {
        uint2 row = uint2(0, 0);
        [loop] for (uint x = across.x; x < across.y; ++x)
        {
            float2 pair;
            if (kind == 0)
            {
                pair = chroma_pairs.Load(int3(x, y, 0)).rg;
            }
            else
            {
                float4 value = luma_or_packed.Load(int3(x, y, 0));
                pair = kind == 1 ? value.gr : value.rb;
            }
            row += uint2(whole(pair.x), whole(pair.y));
        }
        add(first, row.x);
        add(second, row.y);
    }
    return float2(as_float(first), as_float(second)) / float((across.y - across.x) * (down.y - down.x)) * to_eight;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (any(id.xy >= size))
    {
        return;
    }
    float y = mean_luma(id.xy);
    float2 c = mean_chroma(id.xy) - 128.0;
    if (is_full_range != 0)
    {
        y /= 255.0;
        c /= 255.0;
    }
    else
    {
        y = (y - 16.0) / 219.0;
        c /= 224.0;
    }
    float red = y + 2.0 * (1.0 - kr) * c.y;
    float blue = y + 2.0 * (1.0 - kb) * c.x;
    float green = (y - kr * red - kb * blue) / (1.0 - kr - kb);
    uint3 rgb = uint3(clamp(floor(float3(red, green, blue) * 255.0 + 0.5), 0.0, 255.0));
    uint word = rgb.r | rgb.g << 8 | rgb.b << 16 | 0xFF000000;
    pixels.Store((id.y * size.x + id.x) * 4, word);
}
