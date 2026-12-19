// The thumbnail pass (thumbnail.rs): each texel of the thumbnail is the mean of a block of
// `block` x `block` frame pixels, summed as integers and rounded to nearest, so a frame of one
// colour gives exactly that colour. The frame is BGRA8, read as (r, g, b, a), or FP16 scRGB,
// whose block is averaged in linear light and its mean tone-mapped once by tone_map.hlsl
// (prepended), so one colour stays one colour there too; the target is
// R8G8B8A8, the format D3D11 writes through a typed UAV, and takes the mean as (b, g, r, a): its
// bytes in memory are then B, G, R, A, the order the read-back hands on. The alpha byte is the
// brightest channel of an FP16 block's linear mean in hundredths of the SDR white, rounded up and
// at most 255 (thumbnail.rs, Brightest channel); 0 for BGRA8.

Texture2D<float4> frame : register(t0);
RWTexture2D<unorm float4> thumbnail : register(u0);

cbuffer Shape : register(b0)
{
    uint block;   // The side of a block in frame pixels, a power of two.
    uint width;   // The thumbnail's size in texels.
    uint height;
    uint unused;
    float4 tone;  // tone_map.hlsl's levels; x is 0 for a BGRA8 source
};

[numthreads(8, 8, 1)]
void main(uint3 id : SV_DispatchThreadID)
{
    if (id.x >= width || id.y >= height)
    {
        return;
    }
    uint2 corner = id.xy * block;
    uint count = block * block;
    uint3 mean = uint3(0, 0, 0);
    float brightest = 0.0;
    [branch] if (tone.x > 0.0)
    {
        float3 light = float3(0.0, 0.0, 0.0);
        [loop] for (uint y = 0; y < block; y++)
        {
            [loop] for (uint x = 0; x < block; x++)
            {
                // A broken texel counts as black, never as NaN for the block (finite_rgb).
                light += finite_rgb(frame.Load(int3(corner + uint2(x, y), 0)).rgb);
            }
        }
        float3 linear_mean = light / float(count);
        mean = (uint3)(sdr_from_scrgb(linear_mean, tone) * 255.0 + 0.5);
        // In nits over the white's (x), as hundredths: the byte the alpha channel stores.
        float over = max(max(linear_mean.r, linear_mean.g), linear_mean.b) * 80.0 / tone.x;
        brightest = clamp(ceil(over * 100.0), 0.0, 255.0);
    }
    else
    {
        uint3 sum = uint3(0, 0, 0);
        [loop] for (uint y = 0; y < block; y++)
        {
            [loop] for (uint x = 0; x < block; x++)
            {
                float4 pixel = frame.Load(int3(corner + uint2(x, y), 0));
                sum += (uint3)(pixel.rgb * 255.0 + 0.5);
            }
        }
        // At most 255 * 128 * 128 a channel (a frame of 16384 pixels a side), inside 32 bits.
        mean = (sum + count / 2) / count;
    }
    thumbnail[id.xy] = float4((float3)mean.bgr / 255.0, brightest / 255.0);
}
