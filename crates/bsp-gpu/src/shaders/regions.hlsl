// HUD region statistics: per grid cell the mean colour of its source box and one bit per colour
// class, bit for bit equal to bsp_model::detect::reduce (its module doc, rules 1 to 6). The design
// and its trade-off are in bsp-gpu's regions.rs (module doc, Shape); the constant layout matches
// `RegionLayout::plan` there.
//
// A group of 64 threads maps a region's cells in one of two ways, chosen per region and frame
// size (`spans[r].y`):
// - A thread per cell, for cells of at most 64 pixels: the group is a tile of 32 x 2 cells. Each
//   thread sums its few pixels alone and finishes its cell; the tile's bits meet in group memory
//   and each of its mask words is stored once. No thread idles on a 2 x 2 cell.
// - A group per cell, for larger cells: the 64 threads share the cell's pixels, thread 0 turns
//   the sums into the mean and the class bits.
// Groups are numbered across the regions; a dispatch of more than 65535 groups (D3D11's limit
// per dimension) folds into rows of `counts.z` groups.
//
// An FP16 (HDR) capture is tone-mapped to SDR bytes first (tone_map.hlsl, prepended), so
// a profile's rules read the same values as on an SDR capture of the picture.
//
// The sums are exact integers; the means are rebuilt as the CPU's f32 values and the classes
// evaluated in the CPU's operation order. Compiled with IEEE strictness, so no multiply-add is
// fused and no sum is reordered.
//
// A class with a contrast (rule 6) compares its cell with a block of cells above it and one
// below it, in integers. A thread that serves one cell sums the blocks' cells itself, at most 72
// cells of at most 64 pixels each, so every product stays below 2^32 (255 * 64 * 72 * 64). A
// region whose cells get a group each passes the plan only when its grid has too few rows for
// any cell to have both blocks, so there the class holds nowhere and no block is summed.

#define MAX_REGIONS 8
#define MAX_CLASSES 8
#define MAX_RULES 32
#define TILE_W 32
#define TILE_H 2
#define GROUP_THREADS 64

Texture2D<float4> source : register(t0);
RWByteAddressBuffer masks : register(u0);

cbuffer Regions : register(b0)
{
    uint4 boxes[MAX_REGIONS];        // x0, y0, width, height of the region's pixel box
    uint4 grids[MAX_REGIONS];        // grid_w, grid_h, first mask word, mask words per row
    uint4 spans[MAX_REGIONS];        // first group, 1 for a thread per cell or 0, 0, 0
    int4 rule_weights[MAX_RULES];    // class * 4 + constraint: weights of r, g, b, max
    int4 rule_rest[MAX_RULES];       // weight of min, threshold, 0, 0
    uint4 counts;                    // regions, classes, groups per dispatch row, groups in all
    uint4 class_rules[MAX_CLASSES];  // constraints of the class, 0, 0, 0
    uint4 class_blocks[MAX_CLASSES]; // contrast: skip, rows (0 for none), reach, threshold
    float4 tone;                     // tone_map.hlsl's levels; x is 0 for a BGRA8 source
};

groupshared uint channel_sum[3];
groupshared uint tile_bits[MAX_CLASSES * TILE_H];

uint3 byte_rgb(float4 texel)
{
    // UNORM8 to float is exact (k / 255), so this restores the byte k of a BGRA8 capture.
    return uint3(sdr_rgb(texel.rgb, tone) * 255.0 + 0.5);
}

// The CPU's `sum as f32`: round to nearest even at 24 significant bits. utof does not promise
// that rounding above 2^24, so it is done here in integers. Needs s <= 255 * 2^24.
uint round_to_f32_integer(uint s)
{
    if (s < (1u << 24))
    {
        return s;
    }
    uint shift = firstbithigh(s) - 23;
    uint half_unit = 1u << (shift - 1);
    uint rest = s & ((1u << shift) - 1);
    uint kept = s >> shift;
    if (rest > half_unit || (rest == half_unit && (kept & 1) != 0))
    {
        kept += 1;
    }
    return kept << shift;
}

// a / b correctly rounded to f32 (nearest even), for 1 <= b < 2^24 and a / b < 2^24. D3D11's
// divide may be off by more than half an ULP; the CPU's is exact, so the quotient is built bit
// by bit: 24 significant bits, the round bit, and the remainder as the sticky bit.
float exact_quotient(uint a, uint b)
{
    if (a == 0)
    {
        return 0.0;
    }
    uint q = a / b;
    uint r = a - q * b;
    int e = 0;
    [loop] for (uint guard = 0; guard < 64 && q < (1u << 24); ++guard)
    {
        r <<= 1;
        q <<= 1;
        if (r >= b)
        {
            r -= b;
            q |= 1;
        }
        e += 1;
    }
    uint round_bit = q & 1;
    q >>= 1;
    e -= 1;
    if (round_bit != 0 && (r != 0 || (q & 1) != 0))
    {
        q += 1;
    }
    if (q == (1u << 24))
    {
        q >>= 1;
        e -= 1;
    }
    // value = q * 2^-e with q in [2^23, 2^24): biased exponent 127 + 23 - e.
    return asfloat((uint(127 + 23 - e) << 23) | (q & 0x7FFFFFu));
}

// Rule 2: the cell's pixels [x0, x1) x [y0, y1) by integer division, at least one per side.
uint4 cell_rect(uint4 box, uint4 grid, uint cx, uint cy)
{
    uint x0 = box.x + cx * box.z / grid.x;
    uint x1 = max(box.x + (cx + 1) * box.z / grid.x, x0 + 1);
    uint y0 = box.y + cy * box.w / grid.y;
    uint y1 = max(box.y + (cy + 1) * box.w / grid.y, y0 + 1);
    return uint4(x0, y0, x1, y1);
}

// Every pixel of the rectangle, by one thread.
uint3 sum_rect(uint4 rect)
{
    uint3 sum = uint3(0, 0, 0);
    [loop] for (uint y = rect.y; y < rect.w; ++y)
    {
        [loop] for (uint x = rect.x; x < rect.z; ++x)
        {
            sum += byte_rgb(source.Load(int3(int(x), int(y), 0)));
        }
    }
    return sum;
}

// The pixels flat, flat + 64, flat + 128, ... of the rectangle in row order, so the group reads
// 64 neighbouring pixels at a time whatever the cell's width.
uint3 sum_share(uint4 rect, uint flat)
{
    uint width = rect.z - rect.x;
    uint height = rect.w - rect.y;
    uint step_x = GROUP_THREADS % width;
    uint step_y = GROUP_THREADS / width;
    uint x = flat % width;
    uint y = flat / width;
    uint3 sum = uint3(0, 0, 0);
    [loop] while (y < height)
    {
        sum += byte_rgb(source.Load(int3(int(rect.x + x), int(rect.y + y), 0)));
        x += step_x;
        y += step_y;
        if (x >= width)
        {
            x -= width;
            y += 1;
        }
    }
    return sum;
}

// Rules 3 and 4: the mean per channel as the CPU computes it, `sum as f32 / count as f32`, and
// bit c set when every constraint of class c holds for it.
uint class_bits(uint3 sum, uint count)
{
    float r = exact_quotient(round_to_f32_integer(sum.r), count);
    float g = exact_quotient(round_to_f32_integer(sum.g), count);
    float b = exact_quotient(round_to_f32_integer(sum.b), count);
    float hi = max(max(r, g), b);
    float lo = min(min(r, g), b);
    uint bits = 0;
    [loop] for (uint c = 0; c < counts.y; ++c)
    {
        bool holds = true;
        [loop] for (uint n = 0; n < class_rules[c].x; ++n)
        {
            int4 w = rule_weights[c * 4 + n];
            int4 rest = rule_rest[c * 4 + n];
            // The CPU's `sum()` adds the products left to right.
            float weighted = float(w.x) * r;
            weighted = weighted + float(w.y) * g;
            weighted = weighted + float(w.z) * b;
            weighted = weighted + float(w.w) * hi;
            weighted = weighted + float(rest.x) * lo;
            holds = holds && (weighted > float(rest.y));
        }
        if (holds)
        {
            bits |= 1u << c;
        }
    }
    return bits;
}

// Rule 6: whether the cell's mean and the mean of the block of cells [x0, x1] x [top, top + rows)
// are more than `threshold` apart in a channel. The block is summed cell by cell, as the CPU
// does, so a grid finer than its box counts a pixel once per cell it belongs to.
bool differs(uint4 box, uint4 grid, uint3 edges, uint rows, uint3 sum, uint count, uint threshold)
{
    uint3 block = uint3(0, 0, 0);
    uint pixels = 0;
    [loop] for (uint cy = edges.z; cy < edges.z + rows; ++cy)
    {
        [loop] for (uint cx = edges.x; cx <= edges.y; ++cx)
        {
            uint4 rect = cell_rect(box, grid, cx, cy);
            block += sum_rect(rect);
            pixels += (rect.z - rect.x) * (rect.w - rect.y);
        }
    }
    uint limit = threshold * count * pixels;
    uint3 cell_side = sum * pixels;
    uint3 block_side = block * count;
    return any((max(cell_side, block_side) - min(cell_side, block_side)) > limit);
}

// Rule 6: the bits of `bits` whose class has no contrast, or whose cell (cx, cy) stands out
// against the blocks above and below it.
uint standing_out(uint bits, uint4 box, uint4 grid, uint cx, uint cy, uint3 sum, uint count)
{
    [loop] for (uint c = 0; c < counts.y; ++c)
    {
        uint4 block = class_blocks[c];
        if (((bits >> c) & 1u) == 0 || block.y == 0)
        {
            continue;
        }
        uint away = block.x + block.y;
        bool stands = cy >= away && cy + away < grid.y;
        if (stands)
        {
            uint x0 = cx >= block.z ? cx - block.z : 0;
            uint x1 = min(cx + block.z, grid.x - 1);
            stands = differs(box, grid, uint3(x0, x1, cy - away), block.y, sum, count, block.w)
                && differs(box, grid, uint3(x0, x1, cy + block.x + 1), block.y, sum, count, block.w);
        }
        if (!stands)
        {
            bits &= ~(1u << c);
        }
    }
    return bits;
}

[numthreads(TILE_W, TILE_H, 1)]
void main(uint3 group : SV_GroupID, uint3 thread : SV_GroupThreadID, uint flat : SV_GroupIndex)
{
    // Every thread of a group reaches both barriers, so no branch holds one.
    uint index = group.y * counts.z + group.x;
    bool live = index < counts.w;
    uint region = 0;
    [loop] for (uint k = 1; k < counts.x; ++k)
    {
        if (index >= spans[k].x)
        {
            region = k;
        }
    }
    uint4 box = boxes[region];
    uint4 grid = grids[region];
    bool per_thread = spans[region].y != 0;
    uint local = index - spans[region].x;
    // A thread per cell: the tile (tile_x, tile_y), one mask word wide and two rows high.
    uint tile_x = local % grid.w;
    uint tile_y = local / grid.w;
    uint cx = per_thread ? tile_x * TILE_W + thread.x : local % grid.x;
    uint cy = per_thread ? tile_y * TILE_H + thread.y : local / grid.x;
    bool in_grid = live && cx < grid.x && cy < grid.y;
    uint4 rect = cell_rect(box, grid, cx, cy);
    uint count = (rect.z - rect.x) * (rect.w - rect.y);

    if (flat < 3)
    {
        channel_sum[flat] = 0;
    }
    if (flat < MAX_CLASSES * TILE_H)
    {
        tile_bits[flat] = 0;
    }
    GroupMemoryBarrierWithGroupSync();
    if (in_grid && per_thread)
    {
        uint3 sum = sum_rect(rect);
        uint bits = standing_out(class_bits(sum, count), box, grid, cx, cy, sum, count);
        [loop] for (uint c = 0; c < counts.y; ++c)
        {
            if (((bits >> c) & 1u) != 0)
            {
                InterlockedOr(tile_bits[c * TILE_H + thread.y], 1u << thread.x);
            }
        }
    }
    else if (in_grid)
    {
        uint3 sum = sum_share(rect, flat);
        InterlockedAdd(channel_sum[0], sum.r);
        InterlockedAdd(channel_sum[1], sum.g);
        InterlockedAdd(channel_sum[2], sum.b);
    }
    GroupMemoryBarrierWithGroupSync();

    // Rule 5: one bit per cell and class, class-major, then row-major, rows padded to whole
    // words. A cell of its own group ORs its bits in; a tile owns its words and stores them.
    if (in_grid && !per_thread && flat == 0)
    {
        uint3 sum = uint3(channel_sum[0], channel_sum[1], channel_sum[2]);
        uint bits = standing_out(class_bits(sum, count), box, grid, cx, cy, sum, count);
        [loop] for (uint c = 0; c < counts.y; ++c)
        {
            if (((bits >> c) & 1u) != 0)
            {
                uint word = grid.z + (c * grid.y + cy) * grid.w + cx / 32;
                masks.InterlockedOr(word * 4, 1u << (cx % 32));
            }
        }
    }
    uint plane = flat / TILE_H;
    uint row = tile_y * TILE_H + flat % TILE_H;
    if (live && per_thread && plane < counts.y && row < grid.y)
    {
        uint word = grid.z + (plane * grid.y + row) * grid.w + tile_x;
        masks.Store(word * 4, tile_bits[flat]);
    }
}
