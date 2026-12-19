// The HDR to SDR tone map, one source for every pass that reads a capture texture (convert,
// regions, thumbnail): an FP16 scRGB texel to the gamma-encoded sRGB values a BGRA8 capture
// holds. The design and its constants are in bsp-gpu's tone.rs; each pass's constant
// buffer carries the `tone` vector `tone::constants` builds:
//   x: the SDR white in nits, 0 for a BGRA8 source (no tone map)
//   y: the PQ code of the source's peak: the white's in the SDR state, the display peak's (at
//      least the white) in the HDR state, between them while easing (tone.rs, Peak and state)
//   z: the PQ code of the white over y, BT.2390's target maximum
//   w: the knee, BT.2390's KS: below it the curve is the identity

static const float3 TONE_LUMA = float3(0.2126, 0.7152, 0.0722);

// SMPTE ST 2084 (PQ).
static const float PQ_M1 = 0.1593017578125;
static const float PQ_M2 = 78.84375;
static const float PQ_C1 = 0.8359375;
static const float PQ_C2 = 18.8515625;
static const float PQ_C3 = 18.6875;

float pq_from_nits(float nits)
{
    float y = pow(saturate(nits / 10000.0), PQ_M1);
    // Every base of these powers is at least 0; abs() says so to the compiler (its X3571).
    return pow(abs((PQ_C1 + PQ_C2 * y) / (1.0 + PQ_C3 * y)), PQ_M2);
}

float nits_from_pq(float code)
{
    float p = pow(saturate(code), 1.0 / PQ_M2);
    return 10000.0 * pow(abs(max(p - PQ_C1, 0.0) / (PQ_C2 - PQ_C3 * p)), 1.0 / PQ_M1);
}

// The sRGB transfer function (IEC 61966-2-1), per channel, on linear values in [0, 1].
float3 srgb_encode(float3 linear_rgb)
{
    float3 low = linear_rgb * 12.92;
    float3 high = 1.055 * pow(abs(linear_rgb), 1.0 / 2.4) - 0.055;
    return float3(
        linear_rgb.r <= 0.0031308 ? low.r : high.r,
        linear_rgb.g <= 0.0031308 ? low.g : high.g,
        linear_rgb.b <= 0.0031308 ? low.b : high.b);
}

// A texel fit to sum: each NaN or infinite channel (a broken FP16 texel) is 0, so one such texel
// cannot turn the mean of its footprint into NaN, which maps to black. Tested on the exponent's
// bits, which the fast float rules cannot fold away as they may an isnan(). Finite values pass
// unchanged, negative ones too: the out-of-gamut step below needs them.
float3 finite_rgb(float3 texel)
{
    uint3 exponent = asuint(texel) & 0x7f800000u;
    return float3(
        exponent.r == 0x7f800000u ? 0.0 : texel.r,
        exponent.g == 0x7f800000u ? 0.0 : texel.g,
        exponent.b == 0x7f800000u ? 0.0 : texel.b);
}

// An scRGB value (1.0 is 80 nits, BT.709 primaries, negative outside BT.709) as SDR sRGB.
float3 sdr_from_scrgb(float3 scrgb, float4 tone)
{
    float3 nits = scrgb * 80.0;
    float luminance = dot(nits, TONE_LUMA);
    if (luminance <= 0.0)
    {
        return float3(0.0, 0.0, 0.0);
    }
    // Out of gamut: towards the grey of the same luminance until no channel is negative.
    float lowest = min(min(nits.r, nits.g), nits.b);
    if (lowest < 0.0)
    {
        nits = luminance + (nits - luminance) * (luminance / (luminance - lowest));
    }
    // BT.2390's EETF on the brightest channel in PQ, the others scaled with it: the hue stays.
    float highest = max(max(nits.r, nits.g), nits.b);
    float code = min(pq_from_nits(highest) / tone.y, 1.0);
    float mapped = highest;
    if (code > tone.w)
    {
        float t = (code - tone.w) / (1.0 - tone.w);
        float t2 = t * t;
        float t3 = t2 * t;
        float eased = (2.0 * t3 - 3.0 * t2 + 1.0) * tone.w + (t3 - 2.0 * t2 + t) * (1.0 - tone.w)
            + (-2.0 * t3 + 3.0 * t2) * tone.z;
        mapped = nits_from_pq(eased * tone.y);
    }
    // The white is SDR's 1.0; above the source's peak the brightest channel stops there.
    float scale = min(mapped / tone.x, 1.0) / highest;
    return srgb_encode(saturate(nits * scale));
}

// A capture texel as the sRGB values a BGRA8 capture holds: as read for BGRA8, tone-mapped for
// FP16.
float3 sdr_rgb(float3 texel, float4 tone)
{
    float3 rgb = texel;
    [branch] if (tone.x > 0.0)
    {
        rgb = sdr_from_scrgb(texel, tone);
    }
    return rgb;
}
