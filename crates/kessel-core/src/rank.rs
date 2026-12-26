use serde::Deserialize;
use serde::Serialize;

use crate::card::Card;
use crate::card::CardKind;
use crate::card::Hand;

/// Strength category of a resolved hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HandKind {
	/// Two Sylops: 0/0.
	PureSabacc,
	/// A pair, including Sylop + card (the Sylop copies the other card).
	Sabacc { value: u8 },
	/// No pair. `difference = high - low`.
	NonSabacc { difference: u8, low: u8, high: u8 },
}

impl HandKind {
	pub fn is_sabacc(self) -> bool {
		matches!(self, HandKind::PureSabacc | HandKind::Sabacc { .. })
	}

	/// Chips lost by a non-winning player: 1 for a losing pair, otherwise the difference.
	pub fn losing_tax(self) -> u8 {
		match self {
			HandKind::PureSabacc | HandKind::Sabacc { .. } => 1,
			HandKind::NonSabacc { difference, .. } => difference,
		}
	}

	/// Value used to order pairs. Pure Sabacc is 0.
	pub fn pair_value(self) -> Option<u8> {
		match self {
			HandKind::PureSabacc => Some(0),
			HandKind::Sabacc { value } => Some(value),
			HandKind::NonSabacc { .. } => None,
		}
	}
}

/// Round-long effects that change how hands are evaluated.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RankContext {
	/// Sylop counts as 0. Sylop + number is NOT a pair; Pure Sabacc is 0/0 and still the best pair.
	pub markdown: bool,
	/// Pair ranks are inverted: 6/6 is best and Pure Sabacc is worst. Pairs still beat non-pairs.
	pub cook_books: bool,
	/// The chosen pair value is promoted to the top of the pair ranking (below Pure Sabacc when Pure is ranked first).
	pub prime_sabacc: Option<u8>,
	/// Imposters count as 6 and no dice are rolled for them.
	pub major_fraud: bool,
}

/// Result of resolving a hand at reveal time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandEvaluation {
	pub kind: HandKind,
	/// Numeric values used for the Sand and Blood cards, indexed by family.
	pub effective: [u8; 2],
	/// Larger is stronger; equal keys tie.
	pub strength: [u8; 4],
}

/// Order in which pair values rank, strongest first.
///
/// Without tokens: `[0, 1, 2, 3, 4, 5, 6]` (0 is Pure Sabacc).
/// Cook the Books reverses it. Prime Sabacc promotes its pair to the top, except
/// that Pure Sabacc stays ahead of it while Pure is the top-ranked pair.
pub fn pair_order(cook_books: bool, prime_sabacc: Option<u8>) -> [u8; 7] {
	let mut order: Vec<u8> = if cook_books {
		(0..=6u8).rev().collect()
	} else {
		(0..=6u8).collect()
	};
	if let Some(prime) = prime_sabacc {
		let prime = prime.clamp(1, 6);
		order.retain(|value| *value != prime);
		let index = if order.first() == Some(&0) { 1 } else { 0 };
		order.insert(index, prime);
	}
	let mut fixed = [0u8; 7];
	fixed.copy_from_slice(&order);
	fixed
}

/// Comparable strength key for a hand category. Higher is stronger, equal ties.
pub fn strength_of(kind: HandKind, ctx: &RankContext) -> [u8; 4] {
	if let Some(value) = kind.pair_value() {
		let order = pair_order(ctx.cook_books, ctx.prime_sabacc);
		let index = order.iter().position(|entry| *entry == value).unwrap_or(6) as u8;
		return [1, 6 - index, 0, 0];
	}
	match kind {
		HandKind::NonSabacc { difference, low, high } => {
			[0, 7u8.saturating_sub(difference), 7u8.saturating_sub(low), 7u8.saturating_sub(high)]
		}
		_ => [0, 0, 0, 0],
	}
}

/// Resolve a hand into its category and strength.
///
/// `imposter_values` holds the die choice for the Sand and Blood Imposter (if held).
/// Returns `None` only if an Imposter has no value yet and Major Fraud is not active.
pub fn evaluate_hand(
	hand: &Hand,
	imposter_values: &[Option<u8>; 2],
	ctx: &RankContext,
) -> Option<HandEvaluation> {
	let sand = hand[0];
	let blood = hand[1];
	let sand_sylop = sand.kind == CardKind::Sylop;
	let blood_sylop = blood.kind == CardKind::Sylop;

	let resolve_plain = |card: &Card| -> Option<u8> {
		match card.kind {
			CardKind::Number(value) => Some(value),
			CardKind::Imposter => {
				if ctx.major_fraud {
					Some(6)
				} else {
					imposter_values[card.family.index()]
				}
			}
			CardKind::Sylop => None,
		}
	};

	let (kind, effective) = if sand_sylop && blood_sylop {
		(HandKind::PureSabacc, [0, 0])
	} else if sand_sylop || blood_sylop {
		let sylop_index = if sand_sylop { 0 } else { 1 };
		let other = if sand_sylop { blood } else { sand };
		let other_value = resolve_plain(&other)?;
		if ctx.markdown {
			let mut effective = [0u8, 0u8];
			effective[sylop_index] = 0;
			effective[1 - sylop_index] = other_value;
			let kind = HandKind::NonSabacc { difference: other_value, low: 0, high: other_value };
			(kind, effective)
		} else {
			(HandKind::Sabacc { value: other_value }, [other_value, other_value])
		}
	} else {
		let sand_value = resolve_plain(&sand)?;
		let blood_value = resolve_plain(&blood)?;
		let kind = if sand_value == blood_value {
			HandKind::Sabacc { value: sand_value }
		} else {
			let low = sand_value.min(blood_value);
			let high = sand_value.max(blood_value);
			HandKind::NonSabacc { difference: high - low, low, high }
		};
		(kind, [sand_value, blood_value])
	};
	let strength = strength_of(kind, ctx);
	Some(HandEvaluation { kind, effective, strength })
}

#[cfg(test)]
mod tests {
	use super::HandKind;
	use super::RankContext;
	use super::evaluate_hand;
	use super::pair_order;
	use crate::card::Card;
	use crate::card::Family;
	use crate::card::Hand;

	fn hand(sand: Card, blood: Card) -> Hand {
		[sand, blood]
	}

	fn number(value: u8) -> Card {
		Card::number(Family::Sand, value)
	}

	fn compute(sand: Card, blood: Card, ctx: RankContext) -> (HandKind, [u8; 4]) {
		let evaluation = evaluate_hand(&hand(sand, blood), &[None, None], &ctx).expect("hand resolves");
		(evaluation.kind, evaluation.strength)
	}

	#[test]
	fn lower_pair_is_better_and_any_pair_beats_non_pair() {
		let ctx = RankContext::default();
		let (_, pair_one) = compute(number(1), Card::number(Family::Blood, 1), ctx);
		let (_, pair_six) = compute(number(6), Card::number(Family::Blood, 6), ctx);
		let (_, near) = compute(number(1), Card::number(Family::Blood, 2), ctx);
		assert!(pair_one > pair_six);
		assert!(pair_six > near);
	}

	#[test]
	fn difference_first_then_lower_cards() {
		let ctx = RankContext::default();
		let (_, two_three) = compute(number(2), Card::number(Family::Blood, 3), ctx);
		let (_, one_four) = compute(number(1), Card::number(Family::Blood, 4), ctx);
		let (_, one_three) = compute(number(1), Card::number(Family::Blood, 3), ctx);
		let (_, two_four) = compute(number(2), Card::number(Family::Blood, 4), ctx);
		assert!(two_three > one_four, "2/3 (difference 1) beats 1/4 (difference 3)");
		assert!(one_three > two_four, "equal difference: 1/3 beats 2/4");
		let (_, one_three_again) = compute(number(1), Card::number(Family::Blood, 3), ctx);
		assert_eq!(one_three, one_three_again, "identical hands tie");
	}

	#[test]
	fn sylop_pairs_with_other_card_and_pure_is_best() {
		let ctx = RankContext::default();
		let (kind, _) = compute(Card::sylop(Family::Sand), Card::number(Family::Blood, 2), ctx);
		assert_eq!(kind, HandKind::Sabacc { value: 2 });
		let (pure_kind, pure) = compute(Card::sylop(Family::Sand), Card::sylop(Family::Blood), ctx);
		assert_eq!(pure_kind, HandKind::PureSabacc);
		let (_, pair_one) = compute(number(1), Card::number(Family::Blood, 1), ctx);
		let (_, pair_six) = compute(number(6), Card::number(Family::Blood, 6), ctx);
		assert!(pure > pair_one);
		assert!(pair_one > pair_six);
		assert_eq!(pure[0], 1, "Pure Sabacc is a pair");
	}

	#[test]
	fn markdown_makes_sylop_plus_number_a_non_pair_but_pure_stays_top() {
		let ctx = RankContext { markdown: true, ..RankContext::default() };
		let (kind, strength) =
			compute(Card::sylop(Family::Sand), Card::number(Family::Blood, 3), ctx);
		assert_eq!(kind, HandKind::NonSabacc { difference: 3, low: 0, high: 3 });
		assert_eq!(strength[0], 0, "not a pair under Markdown");
		assert_eq!(kind.losing_tax(), 3);
		let (pure_kind, pure) = compute(Card::sylop(Family::Sand), Card::sylop(Family::Blood), ctx);
		assert_eq!(pure_kind, HandKind::PureSabacc);
		let (_, pair_one) = compute(number(1), Card::number(Family::Blood, 1), ctx);
		assert!(pure > pair_one, "Pure (0/0) stays first among pairs");
		// Sylop + 3 (difference 3, low 0) beats 1/4 (difference 3, low 1).
		let (_, one_four) = compute(number(1), Card::number(Family::Blood, 4), ctx);
		assert!(strength > one_four);
	}

	#[test]
	fn cook_the_books_inverts_pair_order_only() {
		let ctx = RankContext { cook_books: true, ..RankContext::default() };
		let (_, pure) = compute(Card::sylop(Family::Sand), Card::sylop(Family::Blood), ctx);
		let (_, pair_one) = compute(number(1), Card::number(Family::Blood, 1), ctx);
		let (_, pair_six) = compute(number(6), Card::number(Family::Blood, 6), ctx);
		let (_, near) = compute(number(1), Card::number(Family::Blood, 2), ctx);
		assert!(pair_six > pair_one);
		assert!(pair_one > pure);
		assert!(pure > near, "pairs still beat non-pairs");
		assert_eq!(pair_order(true, None), [6, 5, 4, 3, 2, 1, 0]);
	}

	#[test]
	fn prime_sabacc_sits_below_pure_normally_and_on_top_under_cook() {
		let ctx = RankContext { prime_sabacc: Some(3), ..RankContext::default() };
		assert_eq!(pair_order(false, Some(3)), [0, 3, 1, 2, 4, 5, 6]);
		let (_, pure) = compute(Card::sylop(Family::Sand), Card::sylop(Family::Blood), ctx);
		let (_, prime) = compute(number(3), Card::number(Family::Blood, 3), ctx);
		let (_, pair_one) = compute(number(1), Card::number(Family::Blood, 1), ctx);
		let (_, pair_two) = compute(number(2), Card::number(Family::Blood, 2), ctx);
		assert!(pure > prime);
		assert!(prime > pair_one);
		assert!(pair_one > pair_two);

		let cooked = RankContext {
			cook_books: true,
			prime_sabacc: Some(3),
			..RankContext::default()
		};
		assert_eq!(pair_order(true, Some(3)), [3, 6, 5, 4, 2, 1, 0]);
		let (_, prime) = compute(number(3), Card::number(Family::Blood, 3), cooked);
		let (_, pair_six) = compute(number(6), Card::number(Family::Blood, 6), cooked);
		let (_, pure) = compute(Card::sylop(Family::Sand), Card::sylop(Family::Blood), cooked);
		assert!(prime > pair_six);
		assert!(pair_six > pure);
	}

	#[test]
	fn markdown_sylop_plus_number_and_cook_combo() {
		let ctx = RankContext {
			markdown: true,
			cook_books: true,
			..RankContext::default()
		};
		// Pure is 0/0 and Cook puts 0 at the bottom of the pair order.
		let (_, pure) = compute(Card::sylop(Family::Sand), Card::sylop(Family::Blood), ctx);
		let (_, pair_one) = compute(number(1), Card::number(Family::Blood, 1), ctx);
		assert!(pair_one > pure);
		// Non-pairs are not inverted by Cook.
		let (_, one_four) = compute(number(1), Card::number(Family::Blood, 4), ctx);
		let (_, two_three) = compute(number(2), Card::number(Family::Blood, 3), ctx);
		assert!(two_three > one_four);
	}

	#[test]
	fn imposter_takes_dice_value_or_six_with_major_fraud() {
		let imposter_hand = hand(Card::imposter(Family::Sand), Card::number(Family::Blood, 4));
		let ctx = RankContext::default();
		let unmet = evaluate_hand(&imposter_hand, &[None, None], &ctx);
		assert!(unmet.is_none());
		let chosen = evaluate_hand(&imposter_hand, &[Some(4), None], &ctx).expect("resolved");
		assert_eq!(chosen.kind, HandKind::Sabacc { value: 4 });
		assert_eq!(chosen.effective, [4, 4]);

		let fraud = RankContext { major_fraud: true, ..RankContext::default() };
		let forced = evaluate_hand(&imposter_hand, &[None, None], &fraud).expect("major fraud resolves");
		assert_eq!(forced.kind, HandKind::NonSabacc { difference: 2, low: 4, high: 6 });
		assert_eq!(forced.effective, [6, 4]);

		// Sylop copies an Imposter's resolved value.
		let sylop_hand = hand(Card::sylop(Family::Sand), Card::imposter(Family::Blood));
		let sylop = evaluate_hand(&sylop_hand, &[None, Some(5)], &ctx).expect("resolved");
		assert_eq!(sylop.kind, HandKind::Sabacc { value: 5 });
	}
}
