//! Deterministic seeded RNG (experiment): SplitMix64 hash of
//! (seed, index, salt) -> f32 in [0,1). Order-independent: copy i's
//! values do not change when n grows or other ops are added.
pub fn hash01(seed: u64, index: u64, salt: u64) -> f32 {
    let mut z = seed.wrapping_add(0x9E3779B97F4A7C15)
        ^ index.wrapping_mul(0xBF58476D1CE4E5B9)
        ^ salt.wrapping_mul(0x94D049BB133111EB);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
    z ^= z >> 31;
    ((z >> 40) as f32) / ((1u64 << 24) as f32)
}
pub fn range(seed: u64, index: u64, salt: u64, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * hash01(seed, index, salt)
}
