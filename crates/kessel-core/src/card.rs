use serde::Deserialize;
use serde::Serialize;

/// The two card families. A hand always holds exactly one card from each family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Family {
	Sand,
	Blood,
}

impl Family {
	pub const ALL: [Family; 2] = [Family::Sand, Family::Blood];

	pub fn index(self) -> usize {
		match self {
			Family::Sand => 0,
			Family::Blood => 1,
		}
	}

	pub fn from_index(index: usize) -> Family {
		match index {
			0 => Family::Sand,
			_ => Family::Blood,
		}
	}

	pub fn name(self) -> &'static str {
		match self {
			Family::Sand => "Sand",
			Family::Blood => "Blood",
		}
	}

	pub fn other(self) -> Family {
		match self {
			Family::Sand => Family::Blood,
			Family::Blood => Family::Sand,
		}
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CardKind {
	Number(u8),
	Imposter,
	Sylop,
}

/// A single card. There are no distinct copies: two Sand 3s are interchangeable.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Card {
	pub family: Family,
	pub kind: CardKind,
}

impl Card {
	pub fn new(family: Family, kind: CardKind) -> Card {
		Card { family, kind }
	}

	pub fn number(family: Family, value: u8) -> Card {
		Card { family, kind: CardKind::Number(value) }
	}

	pub fn imposter(family: Family) -> Card {
		Card { family, kind: CardKind::Imposter }
	}

	pub fn sylop(family: Family) -> Card {
		Card { family, kind: CardKind::Sylop }
	}

	pub fn is_imposter(self) -> bool {
		self.kind == CardKind::Imposter
	}

	pub fn is_sylop(self) -> bool {
		self.kind == CardKind::Sylop
	}

	pub fn label(self) -> String {
		match self.kind {
			CardKind::Number(value) => value.to_string(),
			CardKind::Imposter => "Imposter".to_string(),
			CardKind::Sylop => "Sylop".to_string(),
		}
	}
}

/// One Sand card and one Blood card, indexed by `Family::index()`.
pub type Hand = [Card; 2];

pub const CARDS_PER_FAMILY: usize = 22;
pub const DECK_SIZE: usize = 44;

/// 3 copies of each number 1-6, 3 Imposters and 1 Sylop.
pub fn full_family_deck(family: Family) -> Vec<Card> {
	let mut deck = Vec::with_capacity(CARDS_PER_FAMILY);
	for value in 1..=6u8 {
		for _ in 0..3 {
			deck.push(Card::number(family, value));
		}
	}
	for _ in 0..3 {
		deck.push(Card::imposter(family));
	}
	deck.push(Card::sylop(family));
	deck
}

#[cfg(test)]
mod tests {
	use super::Card;
	use super::CardKind;
	use super::DECK_SIZE;
	use super::Family;
	use super::full_family_deck;

	#[test]
	fn deck_is_44_cards_with_right_composition() {
		let sand = full_family_deck(Family::Sand);
		let blood = full_family_deck(Family::Blood);
		assert_eq!(sand.len() + blood.len(), DECK_SIZE);
		for family in Family::ALL {
			let deck = full_family_deck(family);
			assert_eq!(deck.len(), 22);
			for value in 1..=6u8 {
				let count = deck.iter().filter(|card| card.kind == CardKind::Number(value)).count();
				assert_eq!(count, 3, "value {value} in {:?}", family);
			}
			assert_eq!(deck.iter().filter(|card| card.kind == CardKind::Imposter).count(), 3);
			assert_eq!(deck.iter().filter(|card| card.kind == CardKind::Sylop).count(), 1);
			assert!(deck.iter().all(|card| card.family == family));
		}
		assert_eq!(Card::number(Family::Sand, 3).label(), "3");
	}
}
