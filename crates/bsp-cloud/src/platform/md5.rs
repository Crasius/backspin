//! MD5 of eight streams side by side, one block of each at a time in the lanes of an AVX2 register
//! ([`blocks`]).
//!
//! MD5 has no way to split one stream, and a processor works off a single one at a sixth of what its
//! registers could do. The parts of a file are eight streams, so they are summed in lockstep. It is
//! a checksum here, as S3 asks for it (`crate::verify`); nothing secret or trusted hangs on it, and
//! `crate::sums`' tests hold it against the `md-5` crate.

#![expect(
    clippy::many_single_char_names,
    reason = "the words and rows of RFC 1321 and of a transposed matrix have no longer names"
)]

use std::arch::x86_64::{
    __m256i, _mm256_add_epi32, _mm256_and_si256, _mm256_andnot_si256, _mm256_loadu_si256,
    _mm256_or_si256, _mm256_permute2x128_si256, _mm256_set1_epi32, _mm256_setzero_si256,
    _mm256_slli_epi32, _mm256_srli_epi32, _mm256_storeu_si256, _mm256_unpackhi_epi32,
    _mm256_unpackhi_epi64, _mm256_unpacklo_epi32, _mm256_unpacklo_epi64, _mm256_xor_si256,
};

/// Streams side by side.
pub(crate) const LANES: usize = 8;
/// A block of MD5.
pub(crate) const BLOCK: usize = 64;

/// The four words of a stream's state: one row a word, one column a stream.
pub(crate) type States = [[u32; LANES]; 4];

/// Whether this processor has the registers.
pub(crate) fn has_lanes() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

/// Moves `states` on by the blocks of `streams`, as many as the shortest has. Without the registers
/// ([`has_lanes`]) it does nothing.
pub(crate) fn blocks(states: &mut States, streams: [&[u8]; LANES]) {
    if has_lanes() {
        // SAFETY: the processor has the only feature the function needs, asked for right above.
        unsafe { avx2(states, streams) };
    }
}

#[target_feature(enable = "avx2")]
fn avx2(states: &mut States, streams: [&[u8]; LANES]) {
    let mut state = states.each_ref().map(|row| load(row.as_ptr().cast()));
    let mut left = streams.map(|own| own.as_chunks::<BLOCK>().0.iter());
    loop {
        let mut block = [&[0_u8; BLOCK]; LANES];
        for (own, lane) in block.iter_mut().zip(&mut left) {
            let Some(next) = lane.next() else {
                return store(states, state);
            };
            *own = next;
        }
        let before = state;
        rounds(&mut state, &words(block));
        for (own, before) in state.iter_mut().zip(before) {
            *own = _mm256_add_epi32(*own, before);
        }
    }
}

#[target_feature(enable = "avx2")]
fn load(from: *const u8) -> __m256i {
    // SAFETY: every caller hands the start of 32 bytes it holds: a row of a state, or a half of a
    // block; the load asks for no alignment.
    unsafe { _mm256_loadu_si256(from.cast()) }
}

#[target_feature(enable = "avx2")]
fn store(states: &mut States, state: [__m256i; 4]) {
    for (row, own) in states.iter_mut().zip(state) {
        // SAFETY: a row is 32 bytes and borrowed for this alone; the store asks for no alignment.
        unsafe { _mm256_storeu_si256(row.as_mut_ptr().cast(), own) };
    }
}

/// The sixteen words of a block of each stream, one register a word.
#[target_feature(enable = "avx2")]
fn words(block: [&[u8; BLOCK]; LANES]) -> [__m256i; 16] {
    let halves = block.map(|own| own.as_chunks::<32>().0);
    let turned = |half: usize| {
        turned(
            halves
                .map(|own| own.get(half).map_or(_mm256_setzero_si256(), |own| load(own.as_ptr()))),
        )
    };
    let ([a, b, c, d, e, f, g, h], [i, j, k, l, m, n, o, p]) = (turned(0), turned(1));
    [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p]
}

/// Rows for columns.
#[target_feature(enable = "avx2")]
fn turned([a, b, c, d, e, f, g, h]: [__m256i; 8]) -> [__m256i; 8] {
    let fours = |a, b, c, d| {
        let (low, high) = (_mm256_unpacklo_epi32(a, b), _mm256_unpackhi_epi32(a, b));
        let (low2, high2) = (_mm256_unpacklo_epi32(c, d), _mm256_unpackhi_epi32(c, d));
        [
            _mm256_unpacklo_epi64(low, low2),
            _mm256_unpackhi_epi64(low, low2),
            _mm256_unpacklo_epi64(high, high2),
            _mm256_unpackhi_epi64(high, high2),
        ]
    };
    let ([a, b, c, d], [e, f, g, h]) = (fours(a, b, c, d), fours(e, f, g, h));
    let low = |a, b| _mm256_permute2x128_si256::<0x20>(a, b);
    let high = |a, b| _mm256_permute2x128_si256::<0x31>(a, b);
    [low(a, e), low(b, f), low(c, g), low(d, h), high(a, e), high(b, f), high(c, g), high(d, h)]
}

/// `a = b + ((a + mixed + word + constant) << by)`, the step of every round.
#[target_feature(enable = "avx2")]
fn step<const BY: i32, const REST: i32>(
    [a, b]: [__m256i; 2],
    mixed: __m256i,
    word: __m256i,
    constant: u32,
) -> __m256i {
    let constant = _mm256_set1_epi32(constant.cast_signed());
    let sum = _mm256_add_epi32(_mm256_add_epi32(a, mixed), _mm256_add_epi32(word, constant));
    let turned = _mm256_or_si256(_mm256_slli_epi32::<BY>(sum), _mm256_srli_epi32::<REST>(sum));
    _mm256_add_epi32(b, turned)
}

#[target_feature(enable = "avx2")]
fn f(b: __m256i, c: __m256i, d: __m256i) -> __m256i {
    _mm256_xor_si256(d, _mm256_and_si256(b, _mm256_xor_si256(c, d)))
}

#[target_feature(enable = "avx2")]
fn g(b: __m256i, c: __m256i, d: __m256i) -> __m256i {
    _mm256_or_si256(_mm256_and_si256(d, b), _mm256_andnot_si256(d, c))
}

#[target_feature(enable = "avx2")]
fn h(b: __m256i, c: __m256i, d: __m256i) -> __m256i {
    _mm256_xor_si256(_mm256_xor_si256(b, c), d)
}

#[target_feature(enable = "avx2")]
fn i(b: __m256i, c: __m256i, d: __m256i) -> __m256i {
    let not_d = _mm256_xor_si256(d, _mm256_set1_epi32(-1));
    _mm256_xor_si256(c, _mm256_or_si256(b, not_d))
}

/// Four steps of a round: which words they take, the shifts of the round, the constants.
macro_rules! four {
    ($mix:ident, $state:ident, $words:ident, [$w0:literal $w1:literal $w2:literal $w3:literal],
     [$s0:literal $s1:literal $s2:literal $s3:literal],
     [$k0:literal $k1:literal $k2:literal $k3:literal]) => {
        let [a, b, c, d] = *$state;
        let a = step::<$s0, { 32 - $s0 }>([a, b], $mix(b, c, d), $words[$w0], $k0);
        let d = step::<$s1, { 32 - $s1 }>([d, a], $mix(a, b, c), $words[$w1], $k1);
        let c = step::<$s2, { 32 - $s2 }>([c, d], $mix(d, a, b), $words[$w2], $k2);
        let b = step::<$s3, { 32 - $s3 }>([b, c], $mix(c, d, a), $words[$w3], $k3);
        *$state = [a, b, c, d];
    };
}

/// The 64 steps of RFC 1321.
#[target_feature(enable = "avx2")]
fn rounds(state: &mut [__m256i; 4], w: &[__m256i; 16]) {
    four!(f, state, w, [0 1 2 3], [7 12 17 22], [0xd76a_a478 0xe8c7_b756 0x2420_70db 0xc1bd_ceee]);
    four!(f, state, w, [4 5 6 7], [7 12 17 22], [0xf57c_0faf 0x4787_c62a 0xa830_4613 0xfd46_9501]);
    four!(f, state, w, [8 9 10 11], [7 12 17 22], [0x6980_98d8 0x8b44_f7af 0xffff_5bb1 0x895c_d7be]);
    four!(f, state, w, [12 13 14 15], [7 12 17 22], [0x6b90_1122 0xfd98_7193 0xa679_438e 0x49b4_0821]);
    four!(g, state, w, [1 6 11 0], [5 9 14 20], [0xf61e_2562 0xc040_b340 0x265e_5a51 0xe9b6_c7aa]);
    four!(g, state, w, [5 10 15 4], [5 9 14 20], [0xd62f_105d 0x0244_1453 0xd8a1_e681 0xe7d3_fbc8]);
    four!(g, state, w, [9 14 3 8], [5 9 14 20], [0x21e1_cde6 0xc337_07d6 0xf4d5_0d87 0x455a_14ed]);
    four!(g, state, w, [13 2 7 12], [5 9 14 20], [0xa9e3_e905 0xfcef_a3f8 0x676f_02d9 0x8d2a_4c8a]);
    four!(h, state, w, [5 8 11 14], [4 11 16 23], [0xfffa_3942 0x8771_f681 0x6d9d_6122 0xfde5_380c]);
    four!(h, state, w, [1 4 7 10], [4 11 16 23], [0xa4be_ea44 0x4bde_cfa9 0xf6bb_4b60 0xbebf_bc70]);
    four!(h, state, w, [13 0 3 6], [4 11 16 23], [0x289b_7ec6 0xeaa1_27fa 0xd4ef_3085 0x0488_1d05]);
    four!(h, state, w, [9 12 15 2], [4 11 16 23], [0xd9d4_d039 0xe6db_99e5 0x1fa2_7cf8 0xc4ac_5665]);
    four!(i, state, w, [0 7 14 5], [6 10 15 21], [0xf429_2244 0x432a_ff97 0xab94_23a7 0xfc93_a039]);
    four!(i, state, w, [12 3 10 1], [6 10 15 21], [0x655b_59c3 0x8f0c_cc92 0xffef_f47d 0x8584_5dd1]);
    four!(i, state, w, [8 15 6 13], [6 10 15 21], [0x6fa8_7e4f 0xfe2c_e6e0 0xa301_4314 0x4e08_11a1]);
    four!(i, state, w, [4 11 2 9], [6 10 15 21], [0xf753_7e82 0xbd3a_f235 0x2ad7_d2bb 0xeb86_d391]);
}
