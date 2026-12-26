#![allow(unused_parens)]

//! Heuristic bot. It only ever looks at a `PlayerView`, the same redacted snapshot a
//! human client gets, and returns one action that is present in `view.legal`.
//! It cannot cheat because it has no access to GameState.

use kessel_core::Action;
use kessel_core::Card;
use kessel_core::CardKind;
use kessel_core::DiscardPick;
use kessel_core::Family;
use kessel_core::HandEvaluation;
use kessel_core::HandKind;
use kessel_core::PileKind;
use kessel_core::PileSource;
use kessel_core::PlayerId;
use kessel_core::PlayerView;
use kessel_core::PublicPlayer;
use kessel_core::ShiftToken;
use kessel_core::ViewPhase;
use kessel_core::evaluate_hand;

/// Preference order used when drafting tokens. Each seat starts at a different offset
/// so a table of bots does not end up with three identical sets.
pub const PICK_ORDER: [ShiftToken; 16] = [
	ShiftToken::FreeDraw,
	ShiftToken::GeneralTariff,
	ShiftToken::TargetTariff,
	ShiftToken::Embezzlement,
	ShiftToken::Embargo,
	ShiftToken::Immunity,
	ShiftToken::ExtraRefund,
	ShiftToken::Refund,
	ShiftToken::GeneralAudit,
	ShiftToken::TargetAudit,
	ShiftToken::MajorFraud,
	ShiftToken::CookTheBooks,
	ShiftToken::Markdown,
	ShiftToken::PrimeSabacc,
	ShiftToken::Exhaustion,
	ShiftToken::DirectTransaction,
];

/// The three distinct tokens this bot drafts during the token pick phase.
pub fn token_pick(seat: PlayerId) -> [ShiftToken; 3] {
	let len = PICK_ORDER.len();
	let offset = (usize::from(seat) * 5) % len;
	[PICK_ORDER[offset], PICK_ORDER[(offset + 1) % len], PICK_ORDER[(offset + 2) % len]]
}

/// The bot's next action, or `None` when it has no decision to make in this view
/// (not its turn, round summary waiting for the host, game over, token already picked).
pub fn choose_action(view: &PlayerView) -> Option<Action> {
	match &view.phase {
		ViewPhase::TokenPick => {
			if view.your_picked || view.me().eliminated {
				None
			} else {
				Some(Action::PickTokens { tokens: token_pick(view.you) })
			}
		}
		ViewPhase::Turn => choose_turn(view),
		ViewPhase::Discard { family, .. } => choose_discard(view, *family),
		ViewPhase::TokenRoll { token: ShiftToken::PrimeSabacc, dice } => choose_prime_die(view, *dice),
		ViewPhase::TokenRoll { .. } => None,
		ViewPhase::Reveal => choose_reveal_die(view),
		ViewPhase::RoundEnd | ViewPhase::GameOver => None,
	}
}

/// Imposters have no value until the reveal; before that the bot treats its own as a 3.
fn guess_imposters(view: &PlayerView, hand: &[Card; 2]) -> [Option<u8>; 2] {
	let mut values = view.imposter_values[view.you as usize];
	for (index, card) in hand.iter().enumerate() {
		if card.kind == CardKind::Imposter && values[index].is_none() {
			values[index] = Some(3);
		}
	}
	values
}

fn estimate(view: &PlayerView) -> Option<(HandEvaluation, [Option<u8>; 2])> {
	let hand = view.your_hand?;
	let guesses = guess_imposters(view, &hand);
	let evaluation = evaluate_hand(&hand, &guesses, &view.effects.rank_context())?;
	Some((evaluation, guesses))
}

fn opponents(view: &PlayerView) -> Vec<&PublicPlayer> {
	view
	. players
	. iter()
	. filter(|player| player.player != view.you && !player.eliminated)
	. collect()
}

fn next_active(view: &PlayerView) -> Option<PlayerId> {
	let seats = view.players.len();
	for step in 1..=seats {
		let seat = (usize::from(view.you) + step) % seats;
		if !view.players[seat].eliminated {
			return Some(seat as PlayerId);
		}
	}
	None
}

fn has_play(view: &PlayerView, token: ShiftToken) -> bool {
	view
	. legal
	. iter()
	. any(|action| matches!(action, Action::PlayToken { token: t, .. } if *t == token))
}

fn plain_play(view: &PlayerView, token: ShiftToken) -> Option<Action> {
	view
	. legal
	. iter()
	. find(|action| matches!(action, Action::PlayToken { token: t, target: None } if *t == token))
	. cloned()
}

/// Richest legal target for a token, ignoring ourselves. `require_chip` skips players
/// who have nothing to lose.
fn richest_target(view: &PlayerView, token: ShiftToken, require_chip: bool) -> Option<(PlayerId, u8)> {
	let mut best: Option<(PlayerId, u8)> = None;
	for action in &view.legal {
		let Action::PlayToken { token: action_token, target: Some(target) } = action else {
			continue;
		};
		if *action_token != token || *target == view.you {
			continue;
		}
		let player = &view.players[*target as usize];
		if require_chip && player.chips == 0 {
			continue;
		}
		let replace = match best {
			Some((_, chips)) => player.chips > chips,
			None => true,
		};
		if replace {
			best = Some((*target, player.chips));
		}
	}
	best
}

fn choose_turn(view: &PlayerView) -> Option<Action> {
	if view.active != Some(view.you) {
		return None;
	}
	let (current, _) = estimate(view)?;
	if !view.turn_token_played {
		if let Some(action) = decide_token(view, &current) {
			return Some(action);
		}
	}
	if let Some(action) = decide_draw_or_stand(view, &current) {
		return Some(action);
	}
	view.legal.first().cloned()
}

fn choose_prime_die(view: &PlayerView, dice: [u8; 2]) -> Option<Action> {
	if view.active != Some(view.you) {
		return None;
	}
	let hand = view.your_hand?;
	let guesses = guess_imposters(view, &hand);
	let base = view.effects.rank_context();
	let mut best_index = 0u8;
	let mut best_strength = [0u8; 4];
	for index in 0..2usize {
		let mut ctx = base;
		ctx.prime_sabacc = Some(dice[index]);
		let Some(evaluation) = evaluate_hand(&hand, &guesses, &ctx) else {
			continue;
		};
		if evaluation.strength > best_strength {
			best_strength = evaluation.strength;
			best_index = index as u8;
		}
	}
	Some(Action::ChooseDie { die: best_index })
}

fn choose_reveal_die(view: &PlayerView) -> Option<Action> {
	let offer = view.dice_offer?;
	if offer.player != view.you {
		return None;
	}
	let hand = view.your_hand?;
	let mut guesses = guess_imposters(view, &hand);
	let ctx = view.effects.rank_context();
	let mut best_index = 0u8;
	let mut best_strength = [0u8; 4];
	for index in 0..2usize {
		guesses[offer.family.index()] = Some(offer.dice[index]);
		let Some(evaluation) = evaluate_hand(&hand, &guesses, &ctx) else {
			continue;
		};
		if evaluation.strength > best_strength {
			best_strength = evaluation.strength;
			best_index = index as u8;
		}
	}
	Some(Action::ChooseDie { die: best_index })
}

fn choose_discard(view: &PlayerView, family: Family) -> Option<Action> {
	if view.active != Some(view.you) {
		return None;
	}
	let hand = view.your_hand?;
	let drawn = view.pending_draw?;
	let ctx = view.effects.rank_context();
	let keep_guesses = guess_imposters(view, &hand);
	let mut swapped = hand;
	swapped[family.index()] = drawn;
	let mut swapped_guesses = keep_guesses;
	if drawn.kind == CardKind::Imposter && swapped_guesses[family.index()].is_none() {
		swapped_guesses[family.index()] = Some(3);
	}
	let keep = evaluate_hand(&hand, &keep_guesses, &ctx)?;
	let replace = evaluate_hand(&swapped, &swapped_guesses, &ctx)?;
	if replace.strength > keep.strength {
		Some(Action::Discard { pick: DiscardPick::FromHand })
	} else {
		Some(Action::Discard { pick: DiscardPick::Drawn })
	}
}

/// Would the bot draw right now if it were free to choose?
fn wants_to_draw(view: &PlayerView, current: &HandEvaluation) -> bool {
	if current.kind.is_sabacc() {
		return false;
	}
	let HandKind::NonSabacc { difference, .. } = current.kind else {
		return false;
	};
	let me = view.me();
	if difference >= 2 {
		return true;
	}
	if difference == 1 {
		return me.turns_taken < 2 && me.chips >= 2;
	}
	false
}

fn decide_draw_or_stand(view: &PlayerView, current: &HandEvaluation) -> Option<Action> {
	let hand = view.your_hand?;
	let ctx = view.effects.rank_context();
	let guesses = guess_imposters(view, &hand);

	// 1. Take a face-up discard card when it visibly improves the hand.
	let mut best_discard: Option<([u8; 4], PileSource)> = None;
	for action in &view.legal {
		let Action::Draw { source } = action else {
			continue;
		};
		if source.kind != PileKind::Discard {
			continue;
		}
		let Some(top) = view.piles.family(source.family).discard_top else {
			continue;
		};
		let mut candidate = hand;
		candidate[source.family.index()] = top;
		let mut candidate_guesses = guesses;
		if top.kind == CardKind::Imposter {
			candidate_guesses[source.family.index()] = Some(3);
		}
		let Some(evaluation) = evaluate_hand(&candidate, &candidate_guesses, &ctx) else {
			continue;
		};
		if evaluation.strength > current.strength {
			let replace = match best_discard {
				Some((strength, _)) => evaluation.strength > strength,
				None => true,
			};
			if replace {
				best_discard = Some((evaluation.strength, *source));
			}
		}
	}
	if let Some((_, source)) = best_discard {
		return Some(Action::Draw { source });
	}

	// 2. Blind draw only when the current hand is worth improving.
	if !wants_to_draw(view, current) {
		return Some(Action::Stand);
	}
	let effective = current.effective;
	let preferred = if effective[0] >= effective[1] { Family::Sand } else { Family::Blood };
	for family in [preferred, preferred.other()] {
		let source = PileSource { family, kind: PileKind::Draw };
		if view.legal.contains(&Action::Draw { source }) {
			return Some(Action::Draw { source });
		}
	}
	Some(Action::Stand)
}

fn decide_token(view: &PlayerView, current: &HandEvaluation) -> Option<Action> {
	let me = view.me();
	let pot = me.hand_pot;
	let hand = view.your_hand?;

	// Free Draw when we are going to draw anyway.
	if has_play(view, ShiftToken::FreeDraw) && wants_to_draw(view, current) {
		return plain_play(view, ShiftToken::FreeDraw);
	}
	// Refunds when enough is invested (or we are broke).
	if has_play(view, ShiftToken::Refund) && (pot >= 2 || (pot >= 1 && me.chips == 0)) {
		return plain_play(view, ShiftToken::Refund);
	}
	if has_play(view, ShiftToken::ExtraRefund) && (pot >= 3 || (pot >= 1 && me.chips <= 1)) {
		return plain_play(view, ShiftToken::ExtraRefund);
	}
	// Embezzlement when an opponent has invested chips we can take.
	if has_play(view, ShiftToken::Embezzlement) {
		let drainable = (
			opponents(view)
			. iter()
			. any(|player| player.hand_pot >= 1 && !view.effects.immune[player.player as usize])
		);
		if drainable {
			return plain_play(view, ShiftToken::Embezzlement);
		}
	}
	// Tariffs.
	if has_play(view, ShiftToken::GeneralTariff) {
		let hurt = (
			opponents(view)
			. iter()
			. any(|player| player.chips >= 1 && !view.effects.immune[player.player as usize])
		);
		if hurt {
			return plain_play(view, ShiftToken::GeneralTariff);
		}
	}
	if has_play(view, ShiftToken::TargetTariff) {
		if let Some((target, chips)) = richest_target(view, ShiftToken::TargetTariff, true) {
			if chips >= 1 {
				return Some(Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(target) });
			}
		}
	}
	// Audits.
	if has_play(view, ShiftToken::GeneralAudit) {
		let hurt = opponents(view).iter().any(|player| {
			player.in_stand && player.chips >= 1 && !view.effects.immune[player.player as usize]
		});
		if hurt {
			return plain_play(view, ShiftToken::GeneralAudit);
		}
	}
	if has_play(view, ShiftToken::TargetAudit) {
		if let Some((target, _)) = richest_target(view, ShiftToken::TargetAudit, true) {
			return Some(Action::PlayToken { token: ShiftToken::TargetAudit, target: Some(target) });
		}
	}
	// Embargo the next player when it will actually cost them a draw.
	if has_play(view, ShiftToken::Embargo) {
		if let Some(next) = next_active(view) {
			let seat = next as usize;
			let victim = &view.players[seat];
			if victim.chips >= 1 && !victim.eliminated && !view.effects.immune[seat] {
				return plain_play(view, ShiftToken::Embargo);
			}
		}
	}
	let sand_sylop = hand[0].kind == CardKind::Sylop;
	let blood_sylop = hand[1].kind == CardKind::Sylop;
	// Markdown defends Pure Sabacc and weakens every opponent Sylop pair.
	if has_play(view, ShiftToken::Markdown) && sand_sylop && blood_sylop && !view.effects.markdown {
		return plain_play(view, ShiftToken::Markdown);
	}
	// Cook the Books when we hold a high pair.
	if has_play(view, ShiftToken::CookTheBooks) && !view.effects.cook_books {
		if let HandKind::Sabacc { value } = current.kind {
			if value >= 4 {
				return plain_play(view, ShiftToken::CookTheBooks);
			}
		}
	}
	// Major Fraud when our Imposter becomes a pair with a 6 (or two Imposters pair up).
	if has_play(view, ShiftToken::MajorFraud) && !view.effects.major_fraud {
		let has_imposter = hand.iter().any(|card| card.kind == CardKind::Imposter);
		let all_six_or_imposter = (
			hand
			. iter()
			. all(|card| card.kind == CardKind::Imposter || card.kind == CardKind::Number(6))
		);
		if has_imposter && all_six_or_imposter {
			return plain_play(view, ShiftToken::MajorFraud);
		}
	}
	// Prime Sabacc when our pair is not already the natural best.
	if has_play(view, ShiftToken::PrimeSabacc) && !view.effects.cook_books {
		if let HandKind::Sabacc { value } = current.kind {
			if value >= 2 {
				return plain_play(view, ShiftToken::PrimeSabacc);
			}
		}
	}
	// Immunity protects a made hand later in the round.
	if (
		has_play(view, ShiftToken::Immunity)
		&& !view.effects.immune[view.you as usize]
		&& current.kind.is_sabacc()
		&& me.turns_taken >= 1
	) {
		return plain_play(view, ShiftToken::Immunity);
	}
	// Exhaustion: redraw a terrible hand, or disrupt the chip leader.
	if has_play(view, ShiftToken::Exhaustion) {
		let difference = match current.kind {
			HandKind::NonSabacc { difference, .. } => difference,
			_ => 0,
		};
		let self_action = Action::PlayToken { token: ShiftToken::Exhaustion, target: Some(view.you) };
		if difference >= 4 && view.legal.contains(&self_action) {
			return Some(self_action);
		}
		if difference >= 2 {
			if let Some((target, _)) = richest_target(view, ShiftToken::Exhaustion, false) {
				return Some(Action::PlayToken { token: ShiftToken::Exhaustion, target: Some(target) });
			}
		}
	}
	// Direct Transaction: trade a weak hand with the chip leader.
	if has_play(view, ShiftToken::DirectTransaction) {
		let difference = match current.kind {
			HandKind::NonSabacc { difference, .. } => difference,
			_ => 0,
		};
		if difference >= 3 {
			if let Some((target, _)) = richest_target(view, ShiftToken::DirectTransaction, false) {
				return Some(Action::PlayToken { token: ShiftToken::DirectTransaction, target: Some(target) });
			}
		}
	}
	None
}

#[cfg(test)]
mod tests {
	use super::*;
	use kessel_core::GameConfig;
	use kessel_core::GameState;
	use kessel_core::Phase;

	fn run_bot_game(mut state: GameState) -> GameState {
		let mut steps = 0usize;
		loop {
			steps += 1;
			assert!(steps < 500_000, "bot game did not finish");
			match state.phase().clone() {
				Phase::TokenPick => {
					let mut acted = false;
					for seat in 0..state.players().len() as PlayerId {
						let view = state.view_for(seat).expect("view");
						if let Some(action) = choose_action(&view) {
							assert!(matches!(action, Action::PickTokens { .. }));
							state.apply(seat, action).expect("pick applies");
							acted = true;
							break;
						}
					}
					assert!(acted || !matches!(state.phase(), Phase::TokenPick));
				}
				Phase::RoundEnd => {
					state.apply(0, Action::Continue).expect("host continues");
				}
				Phase::GameOver => break,
				_ => {
					let active = state.active().expect("an active decision maker");
					let view = state.view_for(active).expect("view");
					let action = choose_action(&view).expect("bot has an action");
					assert!(view.legal.contains(&action), "bot chose an illegal action: {action:?}");
					state.apply(active, action).expect("legal action applies");
				}
			}
		}
		state
	}

	#[test]
	fn token_picks_are_three_distinct_tokens() {
		for seat in 0..4u8 {
			let pick = token_pick(seat);
			let mut sorted = pick.to_vec();
			sorted.sort();
			sorted.dedup();
			assert_eq!(sorted.len(), 3, "seat {seat} picked duplicates");
			assert!(sorted.iter().all(|token| ShiftToken::ALL.contains(token)));
		}
	}

	#[test]
	fn bots_finish_games_for_every_table_size_seed_and_variant() {
		let mut finished = 0;
		for seats in 2..=4u8 {
			for seed in 0..20u64 {
				for variant in [false, true] {
					let chips = 4 + (seed as u8 % 5);
					let config = GameConfig {
						seats,
						starting_chips: chips,
						early_reveal_on_all_stand: variant,
						buy_in_credits: 100,
					};
					let state = GameState::new(config, seed * 31 + u64::from(seats)).expect("config");
					let final_state = run_bot_game(state);
					assert!(matches!(final_state.phase(), Phase::GameOver));
					assert!(final_state.active_ids().len() <= 1);
					let outcome = final_state.outcome().expect("outcome");
					assert!(!outcome.winners.is_empty());
					finished += 1;
				}
			}
		}
		assert_eq!(finished, 3 * 20 * 2);
	}

	#[test]
	fn bot_does_not_act_for_other_players() {
		let mut state = GameState::new(GameConfig { seats: 3, ..GameConfig::default() }, 5).expect("config");
		state.apply(0, Action::PickTokens { tokens: token_pick(0) }).expect("pick 0");
		state.apply(1, Action::PickTokens { tokens: token_pick(1) }).expect("pick 1");
		let waiting = state.view_for(2).expect("view");
		assert_eq!(waiting.phase, ViewPhase::TokenPick);
		let action = choose_action(&waiting).expect("seat 2 still has to pick");
		state.apply(2, action).expect("last pick");
		assert_eq!(state.phase(), &Phase::Turn, "game starts once everyone picked");
		for seat in 1..3u8 {
			let view = state.view_for(seat).expect("view");
			assert_eq!(view.phase, ViewPhase::Turn);
			assert!(choose_action(&view).is_none(), "seat {seat} must wait for its turn");
		}
		let view = state.view_for(0).expect("view");
		let action = choose_action(&view).expect("seat 0 acts");
		assert!(view.legal.contains(&action));
	}
}
