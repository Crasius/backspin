// A decoded picture with layers over it, scaled into an NV12 texture. The design is in bsp-gpu's
// compose.rs; the constant layout matches `Constants` there.
//
// One thread per 2x2 block of output pixels: four luma values and their one pair of chroma. All of
// it is whole numbers but the blend of a layer, so a picture without layers keeps its exact codes.
//
// Built twice. With LAY defined it puts the layers on the source picture at its own size, in the part
// they cover; what is scaled reads that part from there.

Texture2D<float4> luma_or_packed : register(t0);
Texture2D<float4> chroma_pairs : register(t1);
ByteAddressBuffer layer_pixels : register(t2);
ByteAddressBuffer axes : register(t3);
Texture2D<float> laid_luma : register(t4);
Texture2D<float2> laid_chroma : register(t5);
RWTexture2D<unorm float> luma_plane : register(u0);
RWTexture2D<unorm float2> chroma_plane : register(u1);

#define MAX_LAYERS 256
#define NO_SOURCE 0
#define PLANAR 1
#define PACKED 2

struct Layer
{
    uint2 origin;  // on the source picture, even
    uint2 size;    // even; zero for a layer that shows nothing
    uint pixels;   // where its rows start in layer_pixels, in bytes
    uint3 unused;
};

cbuffer Params : register(b0)
{
    uint2 target_size;   // output pixels, even
    uint2 origin;        // where the picture stands in the output, even
    uint2 size;          // the picture's size there, even
    uint source_kind;
    uint layer_count;
    uint4 taps;          // per axis: luma across and down, chroma across and down; 0: 1:1
    uint4 axis_at;       // where each axis starts in `axes`, in bytes
    uint is_faded;
    uint is_full;        // the source's codes span 0 to 255
    float2 luma_moves;   // what a step of Cb and one of Cr add to the luma in BT.709; zero in BT.709
    uint4 laid;          // the part of the source with its layers on: its first pixel and its size, even
    float4 chroma_turns; // BT.709's Cb as shares of the source's Cb and Cr, then its Cr
    Layer layers[MAX_LAYERS];
    uint4 fade[32];      // 256 luma codes, then 256 chroma codes, four to a word
};

// What goes out is BT.709 in the limited range: black, and the spans of luma and chroma for 255 steps.
static const uint BLACK = 16;
static const uint LUMA_SPAN = 219;
static const uint CHROMA_SPAN = 224;
// BT.709's luma weights and the divisors of the two colour differences.
static const float3 LUMA_WEIGHTS = float3(0.2126, 0.7152, 0.0722);
static const float2 CHROMA_DIVISORS = float2(1.8556, 1.5748);

uint code(float value)
{
    return uint(value * 255.0 + 0.5);
}

// The source's codes in the limited range, to the nearest one.
uint limited_luma(uint value)
{
    return is_full == 0 ? value : BLACK + (value * LUMA_SPAN + 127) / 255;
}

// 128 stays: 3968 is 128 times what the span lacks to 255.
uint2 limited_chroma(uint2 value)
{
    return is_full == 0 ? value : (value * CHROMA_SPAN + 3968 + 127) / 255;
}

uint faded(uint value, uint plane)
{
    if (is_faded == 0)
    {
        return value;
    }
    uint at = plane * 256 + value;
    return (fade[at / 16][(at / 4) % 4] >> (at % 4 * 8)) & 0xFF;
}

float4 layer_pixel(Layer layer, uint2 at)
{
    uint bits = layer_pixels.Load(layer.pixels + (at.y * layer.size.x + at.x) * 4);
    return float4(bits & 0xFF, (bits >> 8) & 0xFF, (bits >> 16) & 0xFF, bits >> 24);
}

// `under` with the premultiplied `over`, whose own share of the code comes with it.
uint blended(uint under, float over, float alpha)
{
    return uint(clamp(floor(over + float(under) * (255.0 - alpha) / 255.0 + 0.5), 0.0, 255.0));
}

// Whether the source has another matrix than BT.709.
bool is_other()
{
    return source_kind != NO_SOURCE && any(luma_moves != 0.0);
}

// The Cb and Cr of the source picture's codes, from grey, in the limited range.
float2 from_grey(float2 pair)
{
    return float2(limited_chroma(uint2(code(pair.x), code(pair.y)))) - 128.0;
}

// The luma of one pixel of the source picture.
uint plain_luma(uint2 p)
{
    uint value = BLACK;
    if (source_kind == PLANAR)
    {
        value = limited_luma(code(luma_or_packed.Load(int3(p, 0)).r));
    }
    else if (source_kind == PACKED)
    {
        value = limited_luma(code(luma_or_packed.Load(int3(p, 0)).b));
    }
    [branch] if (is_other())
    {
        float2 pair = source_kind == PLANAR
            ? chroma_pairs.Load(int3(p / 2, 0)).rg
            : luma_or_packed.Load(int3(p, 0)).gr;
        value = uint(clamp(floor(value + dot(luma_moves, from_grey(pair)) + 0.5), 0.0, 255.0));
    }
    return value;
}

// The same with the layers over it.
uint source_luma(uint2 p)
{
    uint value = plain_luma(p);
    [loop] for (uint i = 0; i < layer_count; ++i)
    {
        Layer layer = layers[i];
        uint2 at = p - layer.origin;
        if (all(p >= layer.origin) && all(at < layer.size))
        {
            float4 pixel = layer_pixel(layer, at);
            if (pixel.a > 0.0)
            {
                float over = (BLACK * pixel.a + LUMA_SPAN * dot(LUMA_WEIGHTS, pixel.rgb)) / 255.0;
                value = blended(value, over, pixel.a);
            }
        }
    }
    return value;
}

// The Cb and Cr of one 2x2 block of the source picture.
uint2 plain_chroma(uint2 block)
{
    uint2 value = uint2(128, 128);
    if (source_kind == PLANAR)
    {
        float2 pair = chroma_pairs.Load(int3(block, 0)).rg;
        value = limited_chroma(uint2(code(pair.x), code(pair.y)));
    }
    else if (source_kind == PACKED)
    {
        // The mean of the block's four, rounded to the nearest code.
        uint2 sum = uint2(2, 2);
        [unroll] for (uint k = 0; k < 4; ++k)
        {
            float2 pair = luma_or_packed.Load(int3(block * 2 + uint2(k % 2, k / 2), 0)).gr;
            sum += uint2(code(pair.x), code(pair.y));
        }
        value = limited_chroma(sum / 4);
    }
    [branch] if (is_other())
    {
        float2 pair = float2(value) - 128.0;
        float2 turned = float2(dot(chroma_turns.xy, pair), dot(chroma_turns.zw, pair));
        value = uint2(clamp(floor(128.5 + turned), 0.0, 255.0));
    }
    return value;
}

// The same with the layers over it.
uint2 source_chroma(uint2 block)
{
    uint2 value = plain_chroma(block);
    [loop] for (uint i = 0; i < layer_count; ++i)
    {
        Layer layer = layers[i];
        uint2 at = block * 2 - layer.origin;
        if (all(block * 2 >= layer.origin) && all(at < layer.size))
        {
            float4 mean = (layer_pixel(layer, at) + layer_pixel(layer, at + uint2(1, 0))
                + layer_pixel(layer, at + uint2(0, 1)) + layer_pixel(layer, at + uint2(1, 1))) / 4.0;
            if (mean.a > 0.0)
            {
                float2 difference = (mean.br - dot(LUMA_WEIGHTS, mean.rgb)) / CHROMA_DIVISORS;
                float2 over = (128.0 * mean.a + CHROMA_SPAN * difference) / 255.0;
                value = uint2(blended(value.x, over.x, mean.a), blended(value.y, over.y, mean.a));
            }
        }
    }
    return value;
}

// The same for the filter: the layers are on already. A place before the part wraps to one far behind it.
uint taken_luma(uint2 p)
{
    uint value;
    [branch] if (all(p - laid.xy < laid.zw))
    {
        value = code(laid_luma.Load(int3(p, 0)));
    }
    else
    {
        value = plain_luma(p);
    }
    return value;
}

uint2 taken_chroma(uint2 block)
{
    uint2 value;
    [branch] if (all(block - laid.xy / 2 < laid.zw / 2))
    {
        float2 pair = laid_chroma.Load(int3(block, 0));
        value = uint2(code(pair.x), code(pair.y));
    }
    else
    {
        value = plain_chroma(block);
    }
    return value;
}

// The first source pixel of output pixel `at` along an axis; its weights follow.
uint first_of(uint axis, uint at, out uint weights)
{
    uint entry = axis_at[axis] + at * (taps[axis] + 1) * 4;
    weights = entry + 4;
    return axes.Load(entry);
}

// One output value: its source pixels by their weights, which sum to 256 along each axis.
uint2 scaled(uint2 at, uint plane)
{
    uint across = plane * 2;
    uint down = across + 1;
    uint2 weights;
    uint2 first = uint2(first_of(across, at.x, weights.x), first_of(down, at.y, weights.y));
    uint2 sum = uint2(32768, 32768);
    [loop] for (uint j = 0; j < taps[down]; ++j)
    {
        uint row = axes.Load(weights.y + j * 4);
        [loop] for (uint i = 0; i < taps[across]; ++i)
        {
            uint weight = row * axes.Load(weights.x + i * 4);
            if (weight > 0)
            {
                uint2 p = first + uint2(i, j);
                sum += weight * (plane == 0 ? taken_luma(p).xx : taken_chroma(p));
            }
        }
    }
    return sum >> 16;
}

float output_luma(uint2 p)
{
    uint value = BLACK;
    uint2 at = p - origin;
    if (all(p >= origin) && all(at < size))
    {
        value = taps.x == 0 ? source_luma(at) : scaled(at, 0).x;
    }
    return faded(value, 0) / 255.0;
}

float2 output_chroma(uint2 block)
{
    uint2 value = uint2(128, 128);
    uint2 at = block - origin / 2;
    if (all(block >= origin / 2) && all(at < size / 2))
    {
        value = taps.x == 0 ? source_chroma(at) : scaled(at, 1);
    }
    return float2(faded(value.x, 1), faded(value.y, 1)) / 255.0;
}

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
#ifdef LAY
    if (any(id.xy * 2 >= laid.zw))
    {
        return;
    }
    uint2 p = laid.xy + id.xy * 2;
    luma_plane[p] = source_luma(p) / 255.0;
    luma_plane[p + uint2(1, 0)] = source_luma(p + uint2(1, 0)) / 255.0;
    luma_plane[p + uint2(0, 1)] = source_luma(p + uint2(0, 1)) / 255.0;
    luma_plane[p + uint2(1, 1)] = source_luma(p + uint2(1, 1)) / 255.0;
    chroma_plane[p / 2] = source_chroma(p / 2) / 255.0;
#else
    uint2 p = id.xy * 2;
    if (any(p >= target_size))
    {
        return;
    }
    luma_plane[p] = output_luma(p);
    luma_plane[p + uint2(1, 0)] = output_luma(p + uint2(1, 0));
    luma_plane[p + uint2(0, 1)] = output_luma(p + uint2(0, 1));
    luma_plane[p + uint2(1, 1)] = output_luma(p + uint2(1, 1));
    chroma_plane[id.xy] = output_chroma(id.xy);
#endif
}
