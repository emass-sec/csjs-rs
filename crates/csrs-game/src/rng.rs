// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's random number generator (decision G7): Xash3D's `COM_RandomLong` / `COM_RandomFloat`
//! (`engine/common/common.c:55-153`), a Park-Miller minimal standard generator with a Bays-Durham shuffle table
//! (Numerical Recipes' `ran1`), with an explicit seed instead of `time(NULL)`.
//!
//! The C keeps the state in three statics (`idum`, `iy`, `iv`); here it is a value the engine owns, so two servers
//! in one process (tests, the cross-target runner) do not share a sequence, and a run is reproducible from its seed.
//! The draws are exact, including the C's unsigned range arithmetic and its float rounding (`(float)AM * n`).

const IA: i32 = 16807;
const IM: i32 = 2_147_483_647;
const IQ: i32 = 127_773;
const IR: i32 = 2836;
const NTAB: usize = 32;
const NDIV: i32 = 1 + (IM - 1) / NTAB as i32;
const MAX_RANDOM_RANGE: u32 = 0x7FFF_FFFF;
const AM: f64 = 1.0 / IM as f64;
const RNMX: f64 = 1.0 - 1.2e-7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct XashRng {
    idum: i32,
    iy: i32,
    iv: [i32; NTAB],
}

impl XashRng {
    /// `COM_SetRandomSeed(seed)` for a nonzero seed (`common.c:109-117`). Seed 0 means "the clock" in C; here
    /// [`XashRng::from_time`] says so explicitly.
    pub fn new(seed: i32) -> Self {
        let mut r = XashRng { idum: 0, iy: 0, iv: [0; NTAB] };
        r.set_seed(seed);
        r
    }

    /// The generator's whole state `(idum, iy, iv)`, for state hashes and tests.
    pub fn state(&self) -> (i32, i32, &[i32; NTAB]) {
        (self.idum, self.iy, &self.iv)
    }

    /// The seed the C engine takes on its first draw: `idum = -time(NULL)` (`COM_SetRandomSeed(0)`).
    pub fn from_time(unix_seconds: i64) -> Self {
        let mut r = XashRng { idum: 0, iy: 0, iv: [0; NTAB] };
        r.idum = (unix_seconds as i32).wrapping_neg();
        r.fold_seed();
        r
    }

    /// `COM_SetRandomSeed`. Only `idum` changes, as in C; the next draw rebuilds the table because `idum` always
    /// ends up negative. Seed 0 (the clock, in C) is taken as -1: the engine never reads the clock for this.
    pub fn set_seed(&mut self, seed: i32) {
        self.idum = if seed != 0 { seed } else { -1 };
        self.fold_seed();
    }

    fn fold_seed(&mut self) {
        if 1000 < self.idum {
            self.idum = -self.idum;
        } else if -1000 < self.idum {
            self.idum = self.idum.wrapping_sub(22_261_048);
        }
    }

    fn step(idum: i32) -> i32 {
        let k = idum / IQ;
        let mut v = IA.wrapping_mul(idum.wrapping_sub(k.wrapping_mul(IQ))).wrapping_sub(IR.wrapping_mul(k));
        if v < 0 {
            v = v.wrapping_add(IM);
        }
        v
    }

    /// `lran1` (`common.c:65-97`).
    fn lran1(&mut self) -> i32 {
        if self.idum <= 0 || self.iy == 0 {
            self.idum = if self.idum.wrapping_neg() < 1 { 1 } else { self.idum.wrapping_neg() };
            for j in (0..NTAB + 8).rev() {
                self.idum = Self::step(self.idum);
                if j < NTAB {
                    self.iv[j] = self.idum;
                }
            }
            self.iy = self.iv[0];
        }
        self.idum = Self::step(self.idum);
        let j = (self.iy / NDIV) as usize;
        self.iy = self.iv[j];
        self.iv[j] = self.idum;
        self.iy
    }

    /// One raw `lran1` value: what one draw of an unknown range consumes (almost always; a range draw may
    /// reject and draw again). For oracles that skip draws they cannot see.
    pub fn next_raw(&mut self) -> i32 {
        self.lran1()
    }

    /// `COM_RandomLong(lo, hi)`: uniform in `lo..=hi` by rejection; `lo` for an empty or too large range.
    pub fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        let x = (hi.wrapping_sub(lo).wrapping_add(1)) as u32;
        if x == 0 || MAX_RANDOM_RANGE < x.wrapping_sub(1) {
            return lo;
        }
        let max_acceptable = MAX_RANDOM_RANGE - ((MAX_RANDOM_RANGE + 1) % x);
        let n = loop {
            let n = self.lran1() as u32;
            if n <= max_acceptable {
                break n;
            }
        };
        (lo as u32).wrapping_add(n % x) as i32
    }

    /// `COM_RandomFloat(lo, hi)`: `fran1() * (hi - lo) + lo` in single precision.
    pub fn random_float(&mut self, lo: f32, hi: f32) -> f32 {
        let n = self.lran1();
        let mut fl = AM as f32 * n as f32;
        if f64::from(fl) > RNMX {
            fl = RNMX as f32;
        }
        fl * (hi - lo) + lo
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn park_miller_first_value() {
        // With the shuffle table bypassed by construction, the underlying step is the minimal standard: from 1,
        // the 10,000th value is 1,043,618,065 (Park and Miller, CACM 31(10), 1988).
        let mut v = 1;
        for _ in 0..10_000 {
            v = XashRng::step(v);
        }
        assert_eq!(v, 1_043_618_065);
    }

    #[test]
    fn ranges_and_reseed() {
        let mut r = XashRng::new(12345);
        for _ in 0..1000 {
            let v = r.random_long(-3, 7);
            assert!((-3..=7).contains(&v));
            let f = r.random_float(1.0, 2.0);
            assert!((1.0..=2.0).contains(&f));
        }
        assert_eq!(r.random_long(5, 4), 5, "empty range answers lo");
        let a: Vec<i32> = (0..8).map(|_| XashRng::new(99).random_long(0, 1_000_000)).collect();
        assert!(a.windows(2).all(|w| w[0] == w[1]), "same seed, same first draw");
        let mut b = XashRng::new(99);
        let first = b.random_long(0, 1_000_000);
        b.random_long(0, 9);
        b.set_seed(99);
        assert_eq!(b.random_long(0, 1_000_000), first, "a reseed restarts the sequence");
    }
}
