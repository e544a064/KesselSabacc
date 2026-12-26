use serde::Deserialize;
use serde::Serialize;

/// Deterministic PRNG (xoshiro256** seeded through SplitMix64).
///
/// The game only needs reproducible randomness for shuffles and dice; this is not
/// suitable for anything cryptographic.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rng {
	state: [u64; 4],
}

impl Rng {
	pub fn from_seed(seed: u64) -> Rng {
		let mut split = seed;
		let mut state = [0u64; 4];
		for slot in &mut state {
			split = split.wrapping_add(0x9E37_79B9_7F4A_7C15);
			let mut z = split;
			z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
			z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
			*slot = z ^ (z >> 31);
		}
		Rng { state }
	}

	pub fn next_u64(&mut self) -> u64 {
		let result = self.state[1].wrapping_mul(5).rotate_left(7).wrapping_mul(9);
		let t = self.state[1] << 17;
		self.state[2] ^= self.state[0];
		self.state[3] ^= self.state[1];
		self.state[1] ^= self.state[2];
		self.state[0] ^= self.state[3];
		self.state[2] ^= t;
		self.state[3] = self.state[3].rotate_left(45);
		result
	}

	/// Uniform value in `0..n`, using rejection sampling so there is no modulo bias.
	pub fn range(&mut self, n: u32) -> u32 {
		assert!(n > 0, "range bound must be positive");
		let bound = u64::from(n);
		let threshold = bound.wrapping_neg() % bound;
		loop {
			let value = self.next_u64();
			if value >= threshold {
				return (value % bound) as u32;
			}
		}
	}

	pub fn shuffle<T>(&mut self, items: &mut [T]) {
		for i in (1..items.len()).rev() {
			let j = self.range(i as u32 + 1) as usize;
			items.swap(i, j);
		}
	}

	pub fn roll_die(&mut self) -> u8 {
		(self.range(6) + 1) as u8
	}

	pub fn roll_pair(&mut self) -> [u8; 2] {
		let first = self.roll_die();
		let second = self.roll_die();
		[first, second]
	}
}

#[cfg(test)]
mod tests {
	use super::Rng;

	#[test]
	fn same_seed_gives_same_stream() {
		let mut a = Rng::from_seed(42);
		let mut b = Rng::from_seed(42);
		for _ in 0..100 {
			assert_eq!(a.next_u64(), b.next_u64());
		}
	}

	#[test]
	fn dice_stay_in_range() {
		let mut rng = Rng::from_seed(7);
		for _ in 0..10_000 {
			let die = rng.roll_die();
			assert!((1..=6).contains(&die));
		}
	}

	#[test]
	fn shuffle_is_a_permutation() {
		let mut rng = Rng::from_seed(9);
		let mut items: Vec<u32> = (0..52).collect();
		rng.shuffle(&mut items);
		let mut sorted = items.clone();
		sorted.sort();
		assert_eq!(sorted, (0..52).collect::<Vec<u32>>());
		assert_ne!(items, (0..52).collect::<Vec<u32>>());
	}
}
