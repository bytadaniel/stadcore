//! Детерминированный генератор псевдослучайных чисел по строковому `seed`.

/// Простой детерминированный PRNG (SplitMix64), не зависящий от платформы.
#[derive(Debug, Clone)]
pub struct SeededRng {
    state: u64,
}

impl SeededRng {
    /// Инициализирует генератор из строкового `seed` (через FNV-1a 64-bit).
    pub fn from_seed(seed: &str) -> Self {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for &byte in seed.as_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        // Гарантируем ненулевое начальное состояние
        if hash == 0 {
            hash = 0x9e37_79b9_7f4a_7c15;
        }
        Self { state: hash }
    }

    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// Возвращает число в полуинтервале `[min, max)`.
    pub fn gen_range_u64(&mut self, min: u64, max: u64) -> u64 {
        if max <= min {
            return min;
        }
        min + (self.next_u64() % (max - min))
    }

    /// Возвращает число с плавающей точкой в `[min, max)`.
    pub fn gen_range_f64(&mut self, min: f64, max: f64) -> f64 {
        if max <= min {
            return min;
        }
        let unit = (self.next_u64() >> 11) as f64 / ((1_u64 << 53) as f64);
        min + unit * (max - min)
    }
}
