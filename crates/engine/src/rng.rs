//! Random numbers: xoshiro256++ seeded through SplitMix64.
//!
//! Every node draws from its own stream, keyed by the run seed, the node id
//! and a purpose. Editing one part of a design therefore leaves the arrivals
//! and service times of the other parts alone, so before/after comparisons
//! face the same crowd.

#[derive(Clone, Debug)]
pub struct Rng {
    s: [u64; 4],
}

fn splitmix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

impl Rng {
    pub fn new(seed: u64) -> Self {
        let mut x = seed;
        Rng { s: [splitmix(&mut x), splitmix(&mut x), splitmix(&mut x), splitmix(&mut x)] }
    }

    /// A stream for one purpose at one node (FNV-1a over the labels).
    pub fn stream(seed: u64, node: &str, purpose: &str) -> Self {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for b in node.bytes().chain([0xff]).chain(purpose.bytes()) {
            h = (h ^ b as u64).wrapping_mul(0x0000_0100_0000_01b3);
        }
        let mut x = seed;
        Rng::new(splitmix(&mut x) ^ h)
    }

    pub fn next_u64(&mut self) -> u64 {
        let s = &mut self.s;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    /// Uniform in [0, 1).
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64)
    }

    /// Uniform in (0, 1], safe to take the logarithm of.
    fn open(&mut self) -> f64 {
        1.0 - self.uniform()
    }

    pub fn chance(&mut self, p: f64) -> bool {
        // Always draw, so changing a probability does not shift the stream.
        self.uniform() < p
    }

    /// Exponential with mean 1.
    pub fn exp1(&mut self) -> f64 {
        -libm::log(self.open())
    }

    fn normal(&mut self) -> f64 {
        let r = (-2.0 * libm::log(self.open())).sqrt();
        r * libm::cos(2.0 * core::f64::consts::PI * self.uniform())
    }

    /// Gamma with the given mean and coefficient of variation.
    /// cv = 0 is constant and cv = 1 is exponential.
    /// Method: Marsaglia and Tsang (2000), with their boost for shape < 1.
    pub fn gamma(&mut self, mean: f64, cv: f64) -> f64 {
        if mean <= 0.0 {
            return 0.0;
        }
        if cv <= 0.0 {
            return mean;
        }
        if cv == 1.0 {
            return mean * self.exp1();
        }
        let shape = 1.0 / (cv * cv);
        let scale = mean / shape;
        let (k, boost) = if shape < 1.0 { (shape + 1.0, libm::pow(self.open(), 1.0 / shape)) } else { (shape, 1.0) };
        let d = k - 1.0 / 3.0;
        let c = 1.0 / (9.0 * d).sqrt();
        loop {
            let x = self.normal();
            let v = 1.0 + c * x;
            if v <= 0.0 {
                continue;
            }
            let v = v * v * v;
            if libm::log(self.open()) < 0.5 * x * x + d - d * v + d * libm::log(v) {
                return d * v * boost * scale;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand_core::{RngCore, SeedableRng};

    #[test]
    fn matches_the_reference_xoshiro256plusplus() {
        for seed in [0, 1, 42, u64::MAX] {
            let mut theirs = rand_xoshiro::Xoshiro256PlusPlus::seed_from_u64(seed);
            let mut ours = Rng::new(seed);
            for _ in 0..1000 {
                assert_eq!(ours.next_u64(), theirs.next_u64());
            }
        }
    }

    #[test]
    fn gamma_has_the_requested_mean_and_spread() {
        for cv in [0.25, 0.5, 1.0, 1.5, 2.0] {
            let mut r = Rng::new(9);
            let n = 2_000_000;
            let (mut a, mut b) = (0.0, 0.0);
            for _ in 0..n {
                let x = r.gamma(10.0, cv);
                a += x;
                b += x * x;
            }
            let mean = a / n as f64;
            let got = (b / n as f64 - mean * mean).sqrt() / mean;
            assert!((mean / 10.0 - 1.0).abs() < 0.01, "cv {cv}: mean {mean}");
            assert!((got / cv - 1.0).abs() < 0.01, "cv {cv}: got {got}");
        }
    }
}
