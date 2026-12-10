// SPDX-License-Identifier: GPL-3.0-or-later
//! Randomness, injectable. The engine draws the server's initial sequence and the client's cookie
//! from `COM_RandomLong` (`engine/common/common.c:60-151`), Numerical Recipes' `ran1` seeded from
//! the clock. [`EngineRandom`] is that generator; tests inject [`Scripted`] values instead.
//!
//! `ran1` is not a cryptographic generator, in the engine or here. The cookie's anti-spoofing value
//! rests on the client's draw; the server only draws its initial sequence.

/// `COM_RandomLong(lo, hi)`: a value in `lo..=hi`.
pub trait RandomLong {
    fn random_long(&mut self, lo: i32, hi: i32) -> i32;
}

/// The engine's `COM_RandomLong` over `lran1` (Schrage's method, a 32-entry shuffle table).
#[derive(Clone, Debug)]
pub struct EngineRandom {
    idum: i32,
    iy: i32,
    iv: [i32; NTAB],
}

const IA: i32 = 16807;
const IM: i32 = 2147483647;
const IQ: i32 = 127773;
const IR: i32 = 2836;
const NTAB: usize = 32;
const NDIV: i32 = 1 + (IM - 1) / NTAB as i32;
const MAX_RANDOM_RANGE: u32 = 0x7fff_ffff;

impl EngineRandom {
    /// `COM_SetRandomSeed(seed)` with a non-zero seed.
    pub fn seeded(seed: i32) -> Self {
        let mut r = EngineRandom { idum: 0, iy: 0, iv: [0; NTAB] };
        r.set_seed(seed);
        r
    }
    /// `COM_SetRandomSeed(0)`: seeded from the clock, as the engine does on first use.
    pub fn from_time() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1);
        // The C stores -time(NULL) in an int.
        Self::seeded((secs as i64).wrapping_neg() as i32)
    }
    fn set_seed(&mut self, seed: i32) {
        self.idum = seed;
        if 1000 < self.idum {
            self.idum = -self.idum;
        } else if -1000 < self.idum {
            self.idum -= 22261048;
        }
    }
    fn step(idum: &mut i32) {
        let k = *idum / IQ;
        *idum = IA * (*idum - k * IQ) - IR * k;
        if *idum < 0 {
            *idum += IM;
        }
    }
    /// `lran1`.
    fn lran1(&mut self) -> i32 {
        if self.idum <= 0 || self.iy == 0 {
            // `-(idum) < 1`: wrapping, so i32::MIN (undefined in the C) gives 1 instead of a panic.
            self.idum = if self.idum.wrapping_neg() < 1 { 1 } else { -self.idum };
            for j in (0..NTAB + 8).rev() {
                Self::step(&mut self.idum);
                if j < NTAB {
                    self.iv[j] = self.idum;
                }
            }
            self.iy = self.iv[0];
        }
        Self::step(&mut self.idum);
        let j = (self.iy / NDIV) as usize;
        self.iy = self.iv[j];
        self.iv[j] = self.idum;
        self.iy
    }
}

impl RandomLong for EngineRandom {
    fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        let x = hi.wrapping_sub(lo).wrapping_add(1) as u32;
        if x == 0 || MAX_RANDOM_RANGE < x - 1 {
            return lo;
        }
        let max_acceptable = MAX_RANDOM_RANGE - ((MAX_RANDOM_RANGE + 1) % x);
        loop {
            let n = self.lran1() as u32;
            if n <= max_acceptable {
                return lo.wrapping_add((n % x) as i32);
            }
        }
    }
}

/// Test randomness: returns the given values in order (panics when they run out, or when one is
/// outside the requested range, so a test cannot silently draw something it did not script).
#[derive(Clone, Debug, Default)]
pub struct Scripted(pub std::collections::VecDeque<i32>);

impl Scripted {
    pub fn new(values: &[i32]) -> Self {
        Scripted(values.iter().copied().collect())
    }
}

impl RandomLong for Scripted {
    fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        let v = self.0.pop_front().expect("scripted randomness exhausted");
        assert!((lo..=hi).contains(&v), "scripted value {v} outside {lo}..={hi}");
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimal_standard_generator_check_value() {
        // Park and Miller's check for the 16807 / 2^31-1 generator: from 1, the 10000th value is
        // 1043618065. This is the step lran1 uses (Schrage's method).
        let mut x = 1;
        for _ in 0..10000 {
            EngineRandom::step(&mut x);
        }
        assert_eq!(x, 1043618065);
    }

    #[test]
    fn random_long_is_deterministic_and_in_range() {
        let mut a = EngineRandom::seeded(12345);
        let mut b = EngineRandom::seeded(12345);
        for _ in 0..1000 {
            let v = a.random_long(1, (1 << 27) - 1);
            assert_eq!(v, b.random_long(1, (1 << 27) - 1));
            assert!((1..(1 << 27)).contains(&v));
        }
        // Another seed gives another sequence.
        let (mut c, mut d) = (EngineRandom::seeded(12345), EngineRandom::seeded(54321));
        let first: Vec<i32> = (0..8).map(|_| c.random_long(0, 0xffff)).collect();
        assert_ne!(first, (0..8).map(|_| d.random_long(0, 0xffff)).collect::<Vec<_>>());
        // The full range: x = 0 after the wrap, so the engine returns lo.
        assert_eq!(a.random_long(i32::MIN, i32::MAX), i32::MIN);
        assert_eq!(a.random_long(5, 5), 5);
    }
}
