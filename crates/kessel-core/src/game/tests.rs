use super::*;
use crate::rank::HandKind;
use crate::view::PlayerView;
use crate::view::ViewPhase;

const PICKS: [[ShiftToken; 3]; 4] = [
	[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::TargetTariff],
	[ShiftToken::ExtraRefund, ShiftToken::GeneralTariff, ShiftToken::Embargo],
	[ShiftToken::Markdown, ShiftToken::Immunity, ShiftToken::GeneralAudit],
	[ShiftToken::MajorFraud, ShiftToken::Embezzlement, ShiftToken::Exhaustion],
];

fn sand(value: u8) -> Card {
	Card::number(Family::Sand, value)
}

fn blood(value: u8) -> Card {
	Card::number(Family::Blood, value)
}

fn config(seats: u8, chips: u8) -> GameConfig {
	GameConfig { seats, starting_chips: chips, ..GameConfig::default() }
}

fn custom(seats: u8, chips: u8, picks: &[[ShiftToken; 3]]) -> GameState {
	let mut state = GameState::new(config(seats, chips), 4321).expect("valid config");
	for (seat, tokens) in picks.iter().enumerate() {
		state
		. apply(seat as PlayerId, Action::PickTokens { tokens: *tokens })
		. expect("pick tokens");
	}
	state
}

fn start(seats: u8, chips: u8) -> GameState {
	let picks: Vec<[ShiftToken; 3]> = (0..seats as usize).map(|seat| PICKS[seat]).collect();
	custom(seats, chips, &picks)
}

/// Force a hand onto a seat, breaking deck conservation on purpose for focused rule tests.
fn set_hand(state: &mut GameState, seat: PlayerId, sand_card: Card, blood_card: Card) {
	state.players[seat as usize].hand = Some([sand_card, blood_card]);
}

/// Jump to the start of a seat's turn without walking the whole round.
fn set_turn(state: &mut GameState, actor: PlayerId) {
	state.phase = Phase::Turn;
	state.active = Some(actor);
	state.turn_token_played = false;
	state.turn_free_draw = false;
}

fn draw_action(family: Family, kind: PileKind) -> Action {
	Action::Draw { source: PileSource { family, kind } }
}

fn stand(state: &mut GameState, actor: PlayerId) {
	state.apply(actor, Action::Stand).expect("stand");
}

fn cards_of_family(state: &GameState, family: Family) -> usize {
	let in_hands = (
		state
		. players
		. iter()
		. filter_map(|player| player.hand)
		. filter(|hand| hand[family.index()].family == family)
		. count()
	);
	let piles = state.piles.family(family);
	in_hands + piles.draw.len() + piles.discard.len()
}

#[test]
fn token_pick_validation_and_deal() {
	let mut state = GameState::new(config(2, 6), 7).expect("config");
	assert_eq!(state.phase, Phase::TokenPick);
	assert_eq!(state.round, 0);
	assert_eq!(
		state.apply(0, Action::PickTokens { tokens: [
			ShiftToken::Refund,
			ShiftToken::Refund,
			ShiftToken::Embargo,
		] }),
		Err(RuleError::InvalidTokenPick),
	);
	assert_eq!(
		state.apply(0, Action::PickTokens { tokens: [
			ShiftToken::Refund,
			ShiftToken::Embargo,
			ShiftToken::PrimeSabacc,
		] }),
		Ok(()),
	);
	assert_eq!(
		state.apply(0, Action::PickTokens { tokens: [
			ShiftToken::Refund,
			ShiftToken::Embargo,
			ShiftToken::Markdown,
		] }),
		Err(RuleError::AlreadyPicked),
	);
	assert_eq!(state.phase, Phase::TokenPick, "still waiting for seat 1");
	assert_eq!(
		state.apply(1, Action::PickTokens { tokens: [
			ShiftToken::FreeDraw,
			ShiftToken::ExtraRefund,
			ShiftToken::CookTheBooks,
		] }),
		Ok(()),
	);
	assert_eq!(state.round, 1);
	assert_eq!(state.phase, Phase::Turn);
	assert_eq!(state.active, Some(0));
	for seat in 0..2u8 {
		let hand = state.players[seat as usize].hand.expect("dealt");
		assert_eq!(hand[0].family, Family::Sand);
		assert_eq!(hand[1].family, Family::Blood);
		assert_eq!(state.players[seat as usize].tokens.len(), 3);
	}
	for family in Family::ALL {
		let piles = state.piles.family(family);
		assert_eq!(piles.discard.len(), 1, "one card flipped per family");
		assert_eq!(piles.draw.len(), 22 - 2 - 1);
		assert_eq!(cards_of_family(&state, family), 22);
	}
}

#[test]
fn shuffle_is_deterministic_for_a_seed() {
	let build = |seed: u64| {
		let mut state = GameState::new(config(2, 6), seed).expect("config");
		for seat in 0..2u8 {
			state
			. apply(seat, Action::PickTokens { tokens: PICKS[seat as usize] })
			. expect("pick");
		}
		state
	};
	let a = build(99);
	let b = build(99);
	let c = build(100);
	assert_eq!(a.players, b.players);
	assert_eq!(a.piles, b.piles);
	assert!(a.players != c.players || a.piles != c.piles);
}

#[test]
fn view_redacts_opponents_and_serializes() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, sand(2), blood(3));
	set_hand(&mut state, 1, Card::sylop(Family::Sand), blood(6));
	state.players[1].tokens =
		vec![ShiftToken::PrimeSabacc, ShiftToken::TargetAudit, ShiftToken::ExtraRefund];
	state.piles.family_mut(Family::Sand).discard = vec![sand(5)];
	state.piles.family_mut(Family::Blood).discard = vec![blood(4)];

	let view = state.view_for(0).expect("seat 0");
	assert_eq!(view.your_hand, Some([sand(2), blood(3)]));
	assert!(view.players[0].hand.is_none(), "own hand lives in your_hand");
	assert!(view.players[1].hand.is_none(), "opponent hand hidden before reveal");
	assert_eq!(view.players[1].tokens_left, 3);
	assert_eq!(view.your_tokens, PICKS[0].to_vec());
	let json = serde_json::to_string(&view).expect("serialize");
	assert!(!json.contains("Sylop"), "opponent's Sylop card leaked: {json}");
	assert!(!json.contains("PrimeSabacc"), "opponent's secret token leaked: {json}");
	let roundtrip: PlayerView = serde_json::from_str(&json).expect("deserialize");
	assert_eq!(roundtrip, view);

	let other = state.view_for(1).expect("seat 1");
	assert_eq!(other.your_hand, Some([Card::sylop(Family::Sand), blood(6)]));
	assert!(other.players[0].hand.is_none());
	let other_json = serde_json::to_string(&other).expect("serialize");
	assert!(!other_json.contains("FreeDraw"), "seat 0's secret token leaked: {other_json}");
	assert!(other_json.contains("Sylop"), "own hand must be present");
	assert!(state.view_for(2).is_none());
}

#[test]
fn draw_from_draw_pile_is_private_until_discarded() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, sand(2), blood(3));
	set_hand(&mut state, 1, sand(2), blood(3));
	state.piles.family_mut(Family::Sand).discard = vec![sand(4)];
	state.piles.family_mut(Family::Blood).discard = vec![blood(4)];
	state.piles.family_mut(Family::Sand).draw.push(sand(6));

	state.apply(0, draw_action(Family::Sand, PileKind::Draw)).expect("draw");
	assert_eq!(state.players[0].chips, 5);
	assert_eq!(state.players[0].hand_pot, 1);
	assert_eq!(
		state.phase,
		Phase::Discard { drawn: sand(6), source: PileSource { family: Family::Sand, kind: PileKind::Draw } },
	);
	assert_eq!(state.active, Some(0));

	let own = state.view_for(0).expect("seat 0");
	assert_eq!(own.pending_draw, Some(sand(6)));
	assert_eq!(
		own.phase,
		ViewPhase::Discard {
			family: Family::Sand,
			source: PileSource { family: Family::Sand, kind: PileKind::Draw },
		},
	);
	let other = state.view_for(1).expect("seat 1");
	assert_eq!(other.pending_draw, None);
	let json = serde_json::to_string(&other).expect("serialize");
	assert!(!json.contains("\"Number\":6"), "drawn card leaked to opponent: {json}");
	assert_eq!(other.legal, Vec::new(), "only the drawer may choose a discard");
	assert_eq!(state.apply(1, Action::Discard { pick: DiscardPick::Drawn }), Err(RuleError::NotYourTurn));

	state.apply(0, Action::Discard { pick: DiscardPick::FromHand }).expect("discard old card");
	assert_eq!(state.players[0].hand, Some([sand(6), blood(3)]));
	assert_eq!(state.piles.family(Family::Sand).discard, vec![sand(4), sand(2)]);
	assert_eq!(state.players[0].turns_taken, 1);
	assert_eq!(state.players[0].in_stand, false);
	assert_eq!(state.active, Some(1));
	assert_eq!(state.phase, Phase::Turn);
}

#[test]
fn draw_from_discard_is_public_and_can_be_put_back() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, sand(2), blood(3));
	set_hand(&mut state, 1, sand(1), blood(1));
	state.piles.family_mut(Family::Sand).discard = vec![sand(5), sand(4)];

	state.apply(0, draw_action(Family::Sand, PileKind::Discard)).expect("draw from discard");
	assert_eq!(state.piles.family(Family::Sand).discard, vec![sand(5)]);
	assert_eq!(state.players[0].chips, 5);
	let other = state.view_for(1).expect("seat 1");
	assert_eq!(other.pending_draw, Some(sand(4)), "discard-pile draws are public");
	assert_eq!(other.piles.sand.discard_top, Some(sand(5)));
	state.apply(0, Action::Discard { pick: DiscardPick::Drawn }).expect("discard drawn");
	assert_eq!(state.players[0].hand, Some([sand(2), blood(3)]));
	assert_eq!(state.piles.family(Family::Sand).discard, vec![sand(5), sand(4)]);
	assert_eq!(state.players[0].chips, 5);
	assert_eq!(state.players[0].hand_pot, 1);
}

#[test]
fn empty_discard_cannot_be_drawn_and_state_is_untouched() {
	let mut state = start(2, 6);
	state.piles.family_mut(Family::Blood).discard.clear();
	let before = state.clone();
	assert_eq!(
		state.apply(0, draw_action(Family::Blood, PileKind::Discard)),
		Err(RuleError::PileEmpty),
	);
	assert_eq!(state.players, before.players);
	assert_eq!(state.phase, before.phase);
}

#[test]
fn draw_pile_is_rebuilt_from_the_discard_pile() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, sand(2), blood(3));
	let sand_piles = state.piles.family_mut(Family::Sand);
	sand_piles.draw.clear();
	sand_piles.discard = vec![sand(1), sand(4), sand(5)];

	state.apply(0, draw_action(Family::Sand, PileKind::Draw)).expect("draw from rebuilt pile");
	let drawn = match state.phase {
		Phase::Discard { drawn, .. } => drawn,
		_ => panic!("expected discard phase"),
	};
	assert!(drawn == sand(1) || drawn == sand(4) || drawn == sand(5));
	assert_eq!(state.piles.family(Family::Sand).draw.len(), 2);
	assert_eq!(state.piles.family(Family::Sand).discard.len(), 0);
	state.apply(0, Action::Discard { pick: DiscardPick::Drawn }).expect("discard");
	assert_eq!(state.piles.family(Family::Sand).draw.len(), 2);
	assert_eq!(state.piles.family(Family::Sand).discard, vec![drawn]);
}

#[test]
fn three_turns_each_then_reveal_and_host_continues() {
	let mut state = custom(2, 6, &[
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::Embargo, ShiftToken::Markdown, ShiftToken::Immunity],
	]);
	set_hand(&mut state, 0, sand(1), blood(2));
	set_hand(&mut state, 1, sand(2), blood(4));
	for _ in 0..3 {
		stand(&mut state, 0);
		stand(&mut state, 1);
	}
	assert_eq!(state.phase, Phase::RoundEnd);
	assert_eq!(state.active, None);
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![0]);
	assert_eq!(summary.reveal_order, vec![0, 1]);
	assert_eq!(summary.players[1].tax, 2, "2/4 loses 2 chips");
	assert_eq!(state.players[1].chips, 4);
	assert_eq!(state.players[0].chips, 6);
	assert_eq!(state.legal_actions(0), vec![Action::Continue]);
	assert_eq!(state.legal_actions(1), Vec::new());
	assert_eq!(state.apply(1, Action::Continue), Err(RuleError::HostOnly));

	state.apply(0, Action::Continue).expect("continue");
	assert_eq!(state.round, 2);
	assert_eq!(state.starting_player, 1, "starting player rotates");
	assert_eq!(state.active, Some(1));
	assert_eq!(state.phase, Phase::Turn);
	for seat in 0..2usize {
		assert_eq!(state.players[seat].turns_taken, 0);
		assert_eq!(state.players[seat].hand_pot, 0);
		assert_eq!(state.players[seat].in_stand, false);
	}
	assert_eq!(cards_of_family(&state, Family::Sand), 22);
	assert_eq!(cards_of_family(&state, Family::Blood), 22);
}

#[test]
fn not_enough_chips_blocks_drawing_but_free_draw_works() {
	let state_custom = custom(2, 6, &[
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::Embargo, ShiftToken::Markdown, ShiftToken::Immunity],
	]);
	let mut state = state_custom;
	set_hand(&mut state, 0, sand(2), blood(3));
	state.players[0].chips = 0;
	let legal = state.legal_actions(0);
	assert!(legal.contains(&Action::Stand));
	assert!(legal.iter().all(|action| !matches!(action, Action::Draw { .. })), "no chips, no draw");
	assert_eq!(state.apply(0, draw_action(Family::Sand, PileKind::Draw)), Err(RuleError::NotEnoughChips));

	state.apply(0, Action::PlayToken { token: ShiftToken::FreeDraw, target: None }).expect("free draw");
	assert!(state.legal_actions(0).iter().any(|action| matches!(action, Action::Draw { .. })));
	state.apply(0, draw_action(Family::Sand, PileKind::Draw)).expect("free draw");
	assert_eq!(state.players[0].chips, 0);
	assert_eq!(state.players[0].hand_pot, 0);
	state.apply(0, Action::Discard { pick: DiscardPick::Drawn }).expect("discard");
	assert_eq!(state.turn_free_draw, false);
	let tokens_left = state.players[0].tokens.clone();
	assert!(!tokens_left.contains(&ShiftToken::FreeDraw));
	assert_eq!(state.players[0].played_tokens, vec![ShiftToken::FreeDraw]);
}

#[test]
fn only_one_token_per_turn_and_only_owned_tokens() {
	let mut state = custom(2, 6, &[
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::Embargo, ShiftToken::Markdown, ShiftToken::Immunity],
	]);
	set_turn(&mut state, 0);
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::Embargo, target: None }),
		Err(RuleError::TokenNotOwned),
	);
	state.apply(0, Action::PlayToken { token: ShiftToken::Refund, target: None }).expect("refund");
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::ExtraRefund, target: None }),
		Err(RuleError::TokenAlreadyPlayedThisTurn),
	);
	assert!(state.legal_actions(0).iter().all(|action| !matches!(action, Action::PlayToken { .. })));
	set_turn(&mut state, 1);
	assert_eq!(state.apply(0, Action::Stand), Err(RuleError::NotYourTurn));
	state.apply(
		1,
		Action::PlayToken { token: ShiftToken::Embargo, target: None },
	).expect("seat 1 plays own token");
	assert!(state.effects.embargoed[0], "Embargo from seat 1 hits seat 0");
}

#[test]
fn refund_tokens_return_up_to_limit_without_precondition() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Refund, ShiftToken::ExtraRefund, ShiftToken::FreeDraw],
		[ShiftToken::Embargo, ShiftToken::Markdown, ShiftToken::Immunity],
	]);
	state.players[0].chips = 4;
	state.players[0].hand_pot = 2;
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::Refund, target: None }).expect("refund");
	assert_eq!((state.players[0].chips, state.players[0].hand_pot), (6, 0));

	set_turn(&mut state, 0);
	state.players[0].hand_pot = 1;
	state.apply(0, Action::PlayToken { token: ShiftToken::ExtraRefund, target: None }).expect("extra refund");
	assert_eq!((state.players[0].chips, state.players[0].hand_pot), (7, 0));
	assert_eq!(
		state.players[0].played_tokens,
		vec![ShiftToken::Refund, ShiftToken::ExtraRefund],
	);

	let mut empty = custom(2, 6, &[
		[ShiftToken::Refund, ShiftToken::Embezzlement, ShiftToken::FreeDraw],
		[ShiftToken::Embargo, ShiftToken::Markdown, ShiftToken::Immunity],
	]);
	set_turn(&mut empty, 0);
	empty.apply(
		0,
		Action::PlayToken { token: ShiftToken::Refund, target: None },
	).expect("empty refund is legal");
	assert_eq!((empty.players[0].chips, empty.players[0].hand_pot), (6, 0));
	set_turn(&mut empty, 0);
	empty.apply(
		0,
		Action::PlayToken { token: ShiftToken::Embezzlement, target: None },
	).expect("empty embezzlement is legal");
	assert_eq!(empty.players[0].hand_pot, 0);
	assert!(empty.players[0].tokens.contains(&ShiftToken::FreeDraw));
}

#[test]
fn zero_chip_player_can_refund_then_draw() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Refund, ShiftToken::FreeDraw, ShiftToken::ExtraRefund],
		[ShiftToken::Embargo, ShiftToken::Markdown, ShiftToken::Immunity],
	]);
	state.players[0].chips = 0;
	state.players[0].hand_pot = 2;
	set_turn(&mut state, 0);
	assert!(state.legal_actions(0).iter().all(|action| !matches!(action, Action::Draw { .. })));
	state.apply(0, Action::PlayToken { token: ShiftToken::Refund, target: None }).expect("refund");
	assert_eq!(state.players[0].chips, 2);
	assert!(state.legal_actions(0).iter().any(|action| matches!(action, Action::Draw { .. })));
}

#[test]
fn tariff_and_audit_tokens() {
	let mut state = custom(4, 6, &[
		[ShiftToken::GeneralTariff, ShiftToken::TargetTariff, ShiftToken::GeneralAudit],
		[ShiftToken::TargetAudit, ShiftToken::Immunity, ShiftToken::Embargo],
		[ShiftToken::ExtraRefund, ShiftToken::Markdown, ShiftToken::MajorFraud],
		[ShiftToken::Exhaustion, ShiftToken::DirectTransaction, ShiftToken::PrimeSabacc],
	]);
	let chips: Vec<u8> = state.players.iter().map(|player| player.chips).collect();
	assert_eq!(chips, vec![6, 6, 6, 6]);

	set_turn(&mut state, 0);
	state.players[1].chips = 5;
	state.players[2].chips = 1;
	state.players[3].chips = 4;
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::GeneralTariff, target: None },
	).expect("general tariff");
	let chips: Vec<u8> = state.players.iter().map(|player| player.chips).collect();
	assert_eq!(chips, vec![6, 4, 0, 3], "others taxed 1, floored at zero");

	set_turn(&mut state, 0);
	let legal = state.legal_actions(0);
	assert!(legal.contains(&Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(1) }));
	assert!(legal.contains(&Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(2) }));
	assert!(!legal.contains(&Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(0) }));
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::TargetTariff, target: None }),
		Err(RuleError::InvalidTarget),
	);
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(1) },
	).expect("target tariff");
	assert_eq!(state.players[1].chips, 2);
	assert_eq!(state.players[0].chips, 6);

	set_turn(&mut state, 0);
	state.players[0].chips = 6;
	state.players[1].chips = 2;
	state.players[3].chips = 3;
	state.players[1].in_stand = true;
	state.players[2].in_stand = false;
	state.players[3].in_stand = true;
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::GeneralAudit, target: None },
	).expect("general audit");
	let chips: Vec<u8> = state.players.iter().map(|player| player.chips).collect();
	assert_eq!(chips, vec![6, 0, 0, 1], "only players in Stand are taxed 2");
	assert!(state.players[1].in_stand);

	set_turn(&mut state, 1);
	state.players[0].in_stand = true;
	state.players[1].in_stand = false;
	state.players[3].in_stand = false;
	let legal = state.legal_actions(1);
	let audit_actions: Vec<&Action> = (
		legal
		. iter()
		. filter(|action| matches!(action, Action::PlayToken { token: ShiftToken::TargetAudit, .. }))
		. collect()
	);
	assert_eq!(audit_actions.len(), 1, "only players in Stand are legal targets");
	assert!(legal.contains(&Action::PlayToken { token: ShiftToken::TargetAudit, target: Some(0) }));
	assert_eq!(
		state.apply(1, Action::PlayToken { token: ShiftToken::TargetAudit, target: Some(1) }),
		Err(RuleError::InvalidTarget),
	);
	assert_eq!(
		state.apply(1, Action::PlayToken { token: ShiftToken::TargetAudit, target: Some(3) }),
		Err(RuleError::InvalidTarget),
	);
	state.players[0].chips = 6;
	state.apply(
		1,
		Action::PlayToken { token: ShiftToken::TargetAudit, target: Some(0) },
	).expect("target audit");
	assert_eq!(state.players[0].chips, 3, "taxed 3 chips");
}

#[test]
fn immunity_blocks_tariffs_embargo_and_keeps_fix_tokens_working() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Immunity, ShiftToken::MajorFraud, ShiftToken::Refund],
		[ShiftToken::TargetTariff, ShiftToken::GeneralTariff, ShiftToken::Embargo],
	]);
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::Immunity, target: None }).expect("immunity");
	assert_eq!(state.effects.immune, vec![true, false]);

	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::MajorFraud, target: None }).expect("major fraud");
	assert!(state.effects.major_fraud, "Immunity does not stop Fix tokens");

	set_turn(&mut state, 1);
	let legal = state.legal_actions(1);
	assert!(
		legal.iter().all(|action| !matches!(
			action,
			Action::PlayToken { token: ShiftToken::TargetTariff, .. },
		)),
		"immune player cannot be targeted",
	);
	assert_eq!(
		state.apply(1, Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(0) }),
		Err(RuleError::InvalidTarget),
	);
	assert_eq!(
		state.apply(1, Action::PlayToken { token: ShiftToken::GeneralTariff, target: None }),
		Ok(()),
	);
	assert_eq!(state.players[0].chips, 6, "immune player ignores General Tariff");

	set_turn(&mut state, 1);
	state.apply(1, Action::PlayToken { token: ShiftToken::Embargo, target: None }).expect("embargo");
	assert_eq!(state.effects.embargoed, vec![false, false], "Embargo fizzles against an immune next player");
}

#[test]
fn embezzlement_and_general_audit_skip_immune_players() {
	let mut state = custom(3, 6, &[
		[ShiftToken::Embezzlement, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::GeneralAudit, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::Immunity, ShiftToken::FreeDraw, ShiftToken::Refund],
	]);
	state.players[0].hand_pot = 1;
	state.players[1].hand_pot = 2;
	state.players[2].hand_pot = 2;
	set_turn(&mut state, 2);
	state.apply(2, Action::PlayToken { token: ShiftToken::Immunity, target: None }).expect("immunity seat 2");

	set_turn(&mut state, 1);
	state.players[0].in_stand = true;
	state.players[2].in_stand = true;
	state.apply(
		1,
		Action::PlayToken { token: ShiftToken::GeneralAudit, target: None },
	).expect("general audit");
	assert_eq!(state.players[0].chips, 4, "standing, not immune: taxed 2");
	assert_eq!(state.players[2].chips, 6, "immune: not taxed");
	assert_eq!(state.players[1].chips, 6);

	set_turn(&mut state, 0);
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::Embezzlement, target: None },
	).expect("embezzlement");
	assert_eq!(state.players[0].hand_pot, 2, "took 1 from seat 1 only");
	assert_eq!(state.players[1].hand_pot, 1);
	assert_eq!(state.players[2].hand_pot, 2, "immune player's pot is untouched");
}

#[test]
fn embargo_forces_stand_but_still_allows_one_token() {
	let mut state = custom(3, 6, &[
		[ShiftToken::Embargo, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
	]);
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::Embargo, target: None }).expect("embargo");
	assert_eq!(state.effects.embargoed, vec![false, true, false]);
	stand(&mut state, 0);
	assert_eq!(state.active, Some(1));
	let legal = state.legal_actions(1);
	assert!(legal.iter().all(|action| !matches!(action, Action::Draw { .. })), "Embargo blocks Draw");
	assert!(legal.contains(&Action::Stand));
	assert!(legal.contains(&Action::PlayToken { token: ShiftToken::FreeDraw, target: None }));
	assert_eq!(state.apply(1, draw_action(Family::Sand, PileKind::Draw)), Err(RuleError::MustStand));

	state.apply(
		1,
		Action::PlayToken { token: ShiftToken::FreeDraw, target: None },
	).expect("token still allowed");
	assert!(state.legal_actions(1).iter().all(|action| !matches!(action, Action::Draw { .. })));
	stand(&mut state, 1);
	assert_eq!(state.effects.embargoed[1], false, "cleared after the forced stand");
	assert_eq!(state.active, Some(2));
	stand(&mut state, 2);
	assert_eq!(state.active, Some(0));
	stand(&mut state, 0);
	assert_eq!(state.active, Some(1));
	assert!(state.legal_actions(1).iter().any(|action| matches!(action, Action::Draw { .. })));
}

#[test]
fn embargo_played_by_the_last_player_carries_into_the_next_round() {
	let mut state = custom(2, 6, &[
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::Embargo, ShiftToken::Refund, ShiftToken::ExtraRefund],
	]);
	set_hand(&mut state, 0, sand(1), blood(1));
	set_hand(&mut state, 1, sand(2), blood(4));
	state.players[0].turns_taken = 3;
	state.players[1].turns_taken = 2;
	set_turn(&mut state, 1);
	state.apply(1, Action::PlayToken { token: ShiftToken::Embargo, target: None }).expect("embargo");
	assert_eq!(state.effects.embargoed[0], true);
	stand(&mut state, 1);
	assert_eq!(state.phase, Phase::RoundEnd, "round revealed");
	assert_eq!(state.effects.embargoed[0], true, "Embargo survives the reveal");

	state.apply(0, Action::Continue).expect("continue");
	assert_eq!(state.round, 2);
	assert_eq!(state.starting_player, 1);
	assert_eq!(state.active, Some(1));
	stand(&mut state, 1);
	assert_eq!(state.active, Some(0));
	let legal = state.legal_actions(0);
	assert!(legal.iter().all(|action| !matches!(
		action,
		Action::Draw { .. },
	)), "carried Embargo blocks seat 0");
	stand(&mut state, 0);
	assert_eq!(state.effects.embargoed[0], false);
}

#[test]
fn markdown_turns_sylop_plus_number_into_a_non_pair_and_expires_at_reveal() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Markdown, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::ExtraRefund, ShiftToken::Refund, ShiftToken::FreeDraw],
	]);
	set_hand(&mut state, 0, Card::sylop(Family::Sand), blood(3));
	set_hand(&mut state, 1, sand(4), blood(4));
	state.players[0].hand_pot = 2;
	state.players[1].hand_pot = 1;
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::Markdown, target: None }).expect("markdown");
	assert!(state.effects.markdown);
	state.begin_reveal();

	assert_eq!(state.phase, Phase::RoundEnd);
	let summary = state.last_round.clone().expect("summary");
	assert!(summary.effects.markdown);
	assert_eq!(summary.players[0].evaluation.kind, HandKind::NonSabacc { difference: 3, low: 0, high: 3 });
	assert_eq!(summary.players[0].evaluation.effective, [0, 3]);
	assert_eq!(summary.players[0].tax, 3);
	assert_eq!(summary.players[1].evaluation.kind, HandKind::Sabacc { value: 4 });
	assert_eq!(summary.winners, vec![1], "a pair beats Sylop+3 once Sylop counts as 0");
	assert_eq!(state.players[0].chips, 3, "lost 2 invested + 3 tax");
	assert_eq!(state.players[1].chips, 7, "got 1 invested back");
	assert_eq!((state.players[0].hand_pot, state.players[1].hand_pot), (0, 0));
	assert_eq!(state.effects.markdown, false, "expires at the reveal");
}

#[test]
fn cook_the_books_inverts_pairs_at_reveal() {
	let mut state = custom(2, 6, &[
		[ShiftToken::CookTheBooks, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::ExtraRefund, ShiftToken::Refund, ShiftToken::FreeDraw],
	]);
	set_hand(&mut state, 0, sand(6), blood(6));
	set_hand(&mut state, 1, sand(1), blood(1));
	set_turn(&mut state, 0);
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::CookTheBooks, target: None },
	).expect("cook the books");
	state.begin_reveal();
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![0], "6/6 is best while Cook the Books is active");
	assert_eq!(summary.players[1].tax, 1, "losing pair is taxed 1");
	assert_eq!(state.players[1].chips, 5);
	assert_eq!(state.effects.cook_books, false);
}

#[test]
fn prime_sabacc_rolls_then_promotes_the_chosen_pair() {
	let mut state = custom(2, 6, &[
		[ShiftToken::PrimeSabacc, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::ExtraRefund, ShiftToken::Refund, ShiftToken::FreeDraw],
	]);
	set_hand(&mut state, 0, sand(3), blood(3));
	set_hand(&mut state, 1, sand(1), blood(1));
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::PrimeSabacc, target: None }).expect("prime sabacc");
	let dice = match state.phase {
		Phase::TokenRoll { token: ShiftToken::PrimeSabacc, dice } => dice,
		_ => panic!("expected a Prime Sabacc roll"),
	};
	assert!(dice.iter().all(|die| (1..=6).contains(die)));
	assert!(state.turn_token_played);
	assert!(!state.players[0].tokens.contains(&ShiftToken::PrimeSabacc));
	assert_eq!(state.legal_actions(0), vec![Action::ChooseDie { die: 0 }, Action::ChooseDie { die: 1 }]);
	assert!(state.apply(0, draw_action(Family::Sand, PileKind::Draw)).is_err());
	assert_eq!(state.apply(0, Action::ChooseDie { die: 2 }), Err(RuleError::BadDieIndex));
	state.apply(0, Action::ChooseDie { die: 1 }).expect("choose die");
	assert_eq!(state.effects.prime_sabacc, Some(dice[1]));
	assert_eq!(state.phase, Phase::Turn);
	assert!(state.legal_actions(0).iter().all(|action| !matches!(action, Action::PlayToken { .. })));

	// Pin the promoted pair so the scoring assertion does not depend on the random dice.
	state.effects.prime_sabacc = Some(3);
	state.begin_reveal();
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![0], "Prime 3/3 is promoted above 1/1");
	assert_eq!(summary.players[1].tax, 1);
	assert_eq!(state.effects.prime_sabacc, None, "expires at the reveal");
}

#[test]
fn token_play_events_record_target_affected_and_prime_value() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Immunity, ShiftToken::TargetTariff, ShiftToken::PrimeSabacc],
		[ShiftToken::ExtraRefund, ShiftToken::Refund, ShiftToken::FreeDraw],
	]);
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::Immunity, target: None }).expect("immunity");
	let event = state.view_for(1).expect("view").last_token_play.expect("event");
	assert_eq!(event.seq, 1);
	assert_eq!(event.actor, 0);
	assert_eq!(event.token, ShiftToken::Immunity);
	assert_eq!(event.target, None);
	assert_eq!(event.affected, vec![0]);

	set_turn(&mut state, 0);
	state
	. apply(0, Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(1) })
	. expect("target tariff");
	let event = state.last_token_play.clone().expect("event");
	assert_eq!(event.seq, 2);
	assert_eq!(event.token, ShiftToken::TargetTariff);
	assert_eq!(event.target, Some(1));
	assert_eq!(event.affected, vec![1]);

	set_turn(&mut state, 0);
	state
	. apply(0, Action::PlayToken { token: ShiftToken::PrimeSabacc, target: None })
	. expect("prime sabacc");
	let event = state.last_token_play.clone().expect("event");
	assert_eq!(event.seq, 3);
	assert_eq!(event.token, ShiftToken::PrimeSabacc);
	assert_eq!(event.affected, Vec::<PlayerId>::new());
	assert_eq!(event.prime_value, None);
	state.apply(0, Action::ChooseDie { die: 0 }).expect("choose die");
	let event = state.last_token_play.clone().expect("event");
	assert!(event.prime_value.is_some(), "die choice fills the same event");
	assert_eq!(event.seq, 3);
}

#[test]
fn action_events_record_public_action_details() {
	let mut state = start(2, 6);
	let view = state.view_for(0).expect("seat 0 view");
	let event = view.last_action.expect("action event");
	assert_eq!(event.seq, 2);
	assert_eq!(event.actor, 1);
	assert_eq!(event.kind, ActionEventKind::PickTokens);
	let before = event;
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::TargetTariff, target: None }),
		Err(RuleError::InvalidTarget),
	);
	assert_eq!(state.view_for(0).expect("view").last_action, Some(before));
	state
	. apply(0, Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(1) })
	. expect("target tariff");
	let event = state.view_for(1).expect("seat 1 view").last_action.expect("event");
	assert_eq!(event.seq, 3);
	assert_eq!(event.actor, 0);
	assert_eq!(
		event.kind,
		ActionEventKind::PlayToken { token: ShiftToken::TargetTariff, target: Some(1) },
	);
	state.apply(0, Action::Stand).expect("stand");
	let event = state.last_action.expect("stand event");
	assert_eq!(event.kind, ActionEventKind::Stand);
	assert_eq!(state.active, Some(1));
	let old_blood = state.players[1].hand.expect("hand")[Family::Blood.index()];
	state
	. apply(1, Action::Draw { source: PileSource { family: Family::Blood, kind: PileKind::Draw } })
	. expect("draw");
	let event = state.last_action.expect("draw event");
	assert_eq!(event.actor, 1);
	assert_eq!(event.kind, ActionEventKind::Draw { family: Family::Blood });
	state.apply(1, Action::Discard { pick: DiscardPick::FromHand }).expect("discard");
	let event = state.last_action.expect("discard event");
	assert_eq!(event.kind, ActionEventKind::Discard { card: old_blood });
	assert_eq!(state.active, Some(0));
	assert_eq!(state.phase, Phase::Turn);
}

#[test]
fn action_events_cover_die_choices_and_continue() {
	let mut state = custom(2, 6, &[
		[ShiftToken::PrimeSabacc, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::ExtraRefund, ShiftToken::GeneralTariff, ShiftToken::Embargo],
	]);
	set_hand(&mut state, 0, sand(1), blood(2));
	set_hand(&mut state, 1, sand(2), blood(4));
	state.apply(0, Action::PlayToken { token: ShiftToken::PrimeSabacc, target: None }).expect("prime");
	let event = state.last_action.expect("play event");
	assert_eq!(
		event.kind,
		ActionEventKind::PlayToken { token: ShiftToken::PrimeSabacc, target: None },
	);
	let dice = match state.phase {
		Phase::TokenRoll { dice, .. } => dice,
		_ => panic!("expected token roll"),
	};
	state.apply(0, Action::ChooseDie { die: 1 }).expect("choose die");
	let event = state.last_action.expect("die event");
	assert_eq!(
		event.kind,
		ActionEventKind::ChooseDie { value: dice[1], prime: true, family: None },
	);
	for _ in 0..3 {
		stand(&mut state, 0);
		stand(&mut state, 1);
	}
	assert_eq!(state.phase, Phase::RoundEnd);
	state.apply(0, Action::Continue).expect("continue");
	let event = state.last_action.expect("continue event");
	assert_eq!(event.actor, 0);
	assert_eq!(event.kind, ActionEventKind::Continue);
	assert_eq!(state.round, 2);
}

#[test]
fn action_event_records_imposter_die_family() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, Card::imposter(Family::Sand), blood(2));
	set_hand(&mut state, 1, sand(2), blood(4));
	for _ in 0..3 {
		stand(&mut state, 0);
		stand(&mut state, 1);
	}
	let offer = match state.phase {
		Phase::Reveal { offer, .. } => offer,
		_ => panic!("expected reveal"),
	};
	assert_eq!(offer.player, 0);
	state.apply(0, Action::ChooseDie { die: 0 }).expect("choose die");
	let event = state.last_action.expect("event");
	assert_eq!(
		event.kind,
		ActionEventKind::ChooseDie {
			value: offer.dice[0],
			prime: false,
			family: Some(offer.family),
		},
	);
}

#[test]
fn major_fraud_sets_imposters_to_six_without_dice() {
	let mut state = custom(2, 6, &[
		[ShiftToken::MajorFraud, ShiftToken::FreeDraw, ShiftToken::Refund],
		[ShiftToken::ExtraRefund, ShiftToken::Refund, ShiftToken::FreeDraw],
	]);
	set_hand(&mut state, 0, Card::imposter(Family::Sand), blood(6));
	set_hand(&mut state, 1, sand(1), blood(3));
	set_turn(&mut state, 0);
	state.apply(0, Action::PlayToken { token: ShiftToken::MajorFraud, target: None }).expect("major fraud");
	state.begin_reveal();
	assert_eq!(state.phase, Phase::RoundEnd, "no dice choice is needed");
	let summary = state.last_round.clone().expect("summary");
	assert!(summary.effects.major_fraud);
	assert_eq!(summary.players[0].evaluation.kind, HandKind::Sabacc { value: 6 });
	assert_eq!(summary.winners, vec![0]);
	assert_eq!(summary.players[1].tax, 2);
}

#[test]
fn imposter_reveal_order_and_private_state() {
	// Seat 0 has no Imposter, seat 1 has a Sand Imposter, seat 2 has both Imposters:
	// starting from seat 0 the offers must be (1, Sand), (2, Sand), (2, Blood).
	let mut state = start(3, 6);
	set_hand(&mut state, 0, sand(1), blood(2));
	set_hand(&mut state, 1, Card::imposter(Family::Sand), blood(3));
	set_hand(&mut state, 2, Card::imposter(Family::Sand), Card::imposter(Family::Blood));

	state.begin_reveal();
	let mut offers = Vec::new();
	loop {
		let (offer, remaining_players): (DiceOffer, Vec<PlayerId>) = match &state.phase {
			Phase::Reveal { offer, remaining } => (*offer, remaining.iter().map(|(
				player,
				_,
			)| *player).collect()),
			_ => panic!("expected reveal"),
		};
		assert_eq!(state.active, Some(offer.player));
		for seat in 0..3u8 {
			let legal = state.legal_actions(seat);
			if seat == offer.player {
				assert_eq!(legal, vec![Action::ChooseDie { die: 0 }, Action::ChooseDie { die: 1 }]);
			} else {
				assert_eq!(legal, Vec::new(), "only the offered player chooses");
				assert_eq!(
					state.apply(seat, Action::ChooseDie { die: 0 }),
					Err(RuleError::NotYourTurn),
				);
			}
		}
		// Hands are public during the reveal, and nobody sees anything about undrawn piles.
		let spectator = state.view_for(0).expect("seat 0 view");
		assert_eq!(spectator.phase, ViewPhase::Reveal);
		assert_eq!(spectator.dice_offer, Some(offer));
		assert!(spectator.players.iter().all(|player| player.hand.is_some()));
		assert!(spectator.players[1].hand.is_some());
		assert_eq!(spectator.your_hand, Some([sand(1), blood(2)]));
		offers.push((offer.player, offer.family));
		state.apply(offer.player, Action::ChooseDie { die: 0 }).expect("choose");
		if !matches!(state.phase, Phase::Reveal { .. }) {
			break;
		}
		assert!(!remaining_players.is_empty());
	}
	assert_eq!(
		offers,
		vec![
			(1, Family::Sand),
			(2, Family::Sand),
			(2, Family::Blood),
		],
	);
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.players.len(), 3);
	assert!(!state.effects.major_fraud);
	assert!(!summary.winners.is_empty());
	// Resolved Imposter values are public information at reveal; hands are hidden again afterwards.
	for seat in 0..3u8 {
		let public = state.view_for(seat).expect("view");
		assert!(public.players.iter().all(|player| player.hand.is_none() || public.phase != ViewPhase::Turn));
	}
	for (seat, family) in [(1u8, Family::Sand), (2u8, Family::Sand), (2u8, Family::Blood)] {
		assert!(state.imposter_values[seat as usize][family.index()].is_some());
	}
}

#[test]
fn both_imposters_on_one_player_roll_separately() {
	let mut state = start(2, 6);
	set_hand(&mut state, 1, sand(2), blood(2));
	set_hand(&mut state, 0, Card::imposter(Family::Sand), Card::imposter(Family::Blood));
	state.starting_player = 0;
	state.begin_reveal();
	let first = match &state.phase {
		Phase::Reveal { offer, remaining } => {
			assert_eq!(offer.player, 0);
			assert_eq!(offer.family, Family::Sand);
			assert!(offer.dice.iter().all(|die| (1..=6).contains(die)));
			assert_eq!(remaining.len(), 1);
			*offer
		}
		_ => panic!("expected reveal"),
	};
	state.apply(0, Action::ChooseDie { die: 0 }).expect("first die");
	let second = match &state.phase {
		Phase::Reveal { offer, remaining } => {
			assert_eq!(offer.player, 0);
			assert_eq!(offer.family, Family::Blood);
			assert!(remaining.is_empty());
			*offer
		}
		_ => panic!("expected second reveal"),
	};
	state.apply(0, Action::ChooseDie { die: 1 }).expect("second die");
	assert_eq!(state.imposter_values[0], [Some(first.dice[0]), Some(second.dice[1])]);
	assert!(matches!(state.phase, Phase::RoundEnd | Phase::GameOver));
}

#[test]
fn tie_refunds_all_tied_winners_and_taxes_the_rest() {
	let mut state = start(3, 6);
	set_hand(&mut state, 0, sand(1), blood(1));
	set_hand(&mut state, 1, sand(1), blood(1));
	set_hand(&mut state, 2, sand(1), blood(3));
	state.players[0].hand_pot = 2;
	state.players[1].hand_pot = 1;
	state.players[2].hand_pot = 3;
	state.begin_reveal();
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![0, 1]);
	assert_eq!(summary.players[0].refund, 2);
	assert_eq!(summary.players[1].refund, 1);
	assert_eq!(summary.players[2].refund, 0);
	assert_eq!(summary.players[0].tax, 0);
	assert_eq!(summary.players[1].tax, 0);
	assert_eq!(summary.players[2].tax, 2);
	let chips: Vec<u8> = state.players.iter().map(|player| player.chips).collect();
	assert_eq!(chips, vec![8, 7, 4]);
	assert!(state.players.iter().all(|player| player.hand_pot == 0));
}

#[test]
fn losing_pair_is_taxed_one_and_equal_difference_prefers_lower_cards() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, sand(3), blood(3));
	set_hand(&mut state, 1, sand(5), blood(5));
	state.players[0].hand_pot = 1;
	state.players[1].hand_pot = 1;
	state.begin_reveal();
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![0]);
	assert_eq!(summary.players[1].tax, 1, "losing pair is taxed 1, not 0");
	let chips: Vec<u8> = state.players.iter().map(|player| player.chips).collect();
	assert_eq!(chips, vec![7, 5]);
	assert_eq!(state.phase, Phase::RoundEnd);

	let mut non_pair = start(2, 6);
	set_hand(&mut non_pair, 0, sand(1), blood(3));
	set_hand(&mut non_pair, 1, sand(2), blood(4));
	non_pair.begin_reveal();
	let summary = non_pair.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![0], "1/3 beats 2/4 on lower cards");
	assert_eq!(summary.players[1].tax, 2, "difference is still 2");
	assert_eq!(summary.players[0].evaluation.kind, HandKind::NonSabacc { difference: 2, low: 1, high: 3 });
}

#[test]
fn exhaustion_and_direct_transaction_swap_and_redraw() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Exhaustion, ShiftToken::DirectTransaction, ShiftToken::FreeDraw],
		[ShiftToken::Immunity, ShiftToken::Refund, ShiftToken::ExtraRefund],
	]);
	set_hand(&mut state, 0, sand(1), blood(6));
	set_hand(&mut state, 1, sand(2), blood(3));
	state.piles.family_mut(Family::Sand).draw.push(sand(2));
	state.piles.family_mut(Family::Blood).draw.push(blood(5));

	set_turn(&mut state, 0);
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::Exhaustion, target: Some(0) },
	).expect("exhaust self");
	assert_eq!(state.players[0].hand, Some([sand(2), blood(5)]));
	assert_eq!(state.piles.family(Family::Sand).discard.last(), Some(&sand(1)));
	assert_eq!(state.piles.family(Family::Blood).discard.last(), Some(&blood(6)));

	set_turn(&mut state, 0);
	state.players[1].hand = Some([sand(2), blood(3)]);
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::DirectTransaction, target: Some(0) }),
		Err(RuleError::InvalidTarget),
		"Direct Transaction needs another player",
	);
	state.apply(
		0,
		Action::PlayToken { token: ShiftToken::DirectTransaction, target: Some(1) },
	).expect("trade");
	assert_eq!(state.players[0].hand, Some([sand(2), blood(3)]));
	assert_eq!(state.players[1].hand, Some([sand(2), blood(5)]));
}

#[test]
fn targeted_trick_tokens_cannot_hit_an_immune_player() {
	let mut state = custom(2, 6, &[
		[ShiftToken::Exhaustion, ShiftToken::DirectTransaction, ShiftToken::TargetTariff],
		[ShiftToken::Immunity, ShiftToken::Refund, ShiftToken::ExtraRefund],
	]);
	set_hand(&mut state, 0, sand(1), blood(6));
	set_hand(&mut state, 1, sand(2), blood(3));
	state.players[1].tokens = vec![ShiftToken::Refund, ShiftToken::ExtraRefund, ShiftToken::FreeDraw];
	state.effects.immune[1] = true;
	set_turn(&mut state, 0);
	let legal = state.legal_actions(0);
	let targeted: Vec<&Action> = (
		legal
		. iter()
		. filter(|action| matches!(action, Action::PlayToken { .. }))
		. collect()
	);
	assert_eq!(targeted.len(), 1, "only Exhaustion on self remains legal");
	assert!(matches!(targeted[0], Action::PlayToken { token: ShiftToken::Exhaustion, target: Some(0) }));
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::DirectTransaction, target: Some(1) }),
		Err(RuleError::InvalidTarget),
	);
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::Exhaustion, target: Some(1) }),
		Err(RuleError::InvalidTarget),
	);
	assert_eq!(
		state.apply(0, Action::PlayToken { token: ShiftToken::TargetTariff, target: Some(1) }),
		Err(RuleError::InvalidTarget),
	);
}

#[test]
fn elimination_after_reveal_skips_eliminated_seats_next_round() {
	let mut state = start(3, 6);
	set_hand(&mut state, 0, sand(1), blood(4));
	set_hand(&mut state, 1, sand(6), blood(1));
	set_hand(&mut state, 2, sand(1), blood(1));
	state.players[0].chips = 1;
	state.players[1].chips = 9;
	state.begin_reveal();
	let summary = state.last_round.clone().expect("summary");
	assert_eq!(summary.winners, vec![2], "1/1 is the best pair");
	assert_eq!(summary.players[0].tax, 3);
	assert_eq!(summary.players[0].chips_after, 0);
	assert_eq!(summary.eliminated_this_round, vec![0]);
	assert_eq!(state.phase, Phase::RoundEnd, "two players still have chips");
	assert!(state.players[0].eliminated);
	assert_eq!(state.players[1].chips, 4, "6/1 is not a pair: taxed the difference 5 (9 - 5)");
}

#[test]
fn eliminated_host_can_still_continue_and_rotation_skips_the_seat() {
	let mut state = start(3, 6);
	set_hand(&mut state, 0, sand(1), blood(4));
	set_hand(&mut state, 1, sand(6), blood(1));
	set_hand(&mut state, 2, sand(1), blood(1));
	state.players[0].chips = 1;
	state.players[1].chips = 9;
	state.begin_reveal();
	assert_eq!(state.players[1].chips, 4, "6/1 has difference 5: 9 - 5 = 4");
	assert_eq!(state.players[0].eliminated, true);
	assert_eq!(state.phase, Phase::RoundEnd);
	assert_eq!(state.legal_actions(0), vec![Action::Continue], "seat 0 hosts even when eliminated");
	state.apply(0, Action::Continue).expect("host continues");
	assert_eq!(state.round, 2);
	assert_eq!(state.starting_player, 1, "rotation skips eliminated seat 0");
	assert_eq!(state.active, Some(1));
	assert_eq!(state.players[0].hand, None);
	assert!(state.players[1].hand.is_some());
	assert!(state.players[2].hand.is_some());
	assert_eq!(state.legal_actions(0), Vec::new());
	stand(&mut state, 1);
	assert_eq!(state.active, Some(2), "turn order skips eliminated seat 0");
	stand(&mut state, 2);
	assert_eq!(state.active, Some(1), "two-player cycle now");
}

#[test]
fn last_player_with_chips_wins_the_game() {
	let mut state = start(2, 6);
	set_hand(&mut state, 0, sand(1), blood(1));
	set_hand(&mut state, 1, sand(1), blood(3));
	state.players[1].chips = 2;
	state.begin_reveal();
	assert_eq!(state.phase, Phase::GameOver);
	assert_eq!(state.active, None);
	let outcome = state.outcome.clone().expect("outcome");
	assert_eq!(outcome.winners, vec![0]);
	assert_eq!(outcome.reason, OutcomeReason::LastWithChips);
	assert_eq!(outcome.credits_pot, 200);
	assert!(state.players[1].eliminated);
	assert_eq!(state.legal_actions(0), Vec::new());
	assert_eq!(state.apply(0, Action::Continue), Err(RuleError::WrongPhase("the game is over")));
	let view = state.view_for(0).expect("view");
	assert_eq!(view.phase, ViewPhase::GameOver);
	assert_eq!(view.outcome.as_ref().map(|o| o.winners.clone()), Some(vec![0]));
	assert_eq!(view.last_round.as_ref().map(|r| r.winners.clone()), Some(vec![0]));
}

#[test]
fn if_nobody_has_chips_left_the_round_winners_win_the_game() {
	let mut state = start(2, 6);
	state.players[0].chips = 0;
	state.players[1].chips = 0;
	set_hand(&mut state, 0, sand(1), blood(1));
	set_hand(&mut state, 1, sand(1), blood(3));
	state.begin_reveal();
	assert_eq!(state.phase, Phase::GameOver);
	let outcome = state.outcome.clone().expect("outcome");
	assert_eq!(outcome.winners, vec![0]);
	assert_eq!(outcome.reason, OutcomeReason::AllEliminated);
	assert!(state.players.iter().all(|player| player.eliminated));
}

#[test]
fn early_reveal_variant_triggers_only_after_a_full_cycle_of_stands() {
	let picks = &[
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::Markdown, ShiftToken::Immunity, ShiftToken::Embargo],
		[ShiftToken::MajorFraud, ShiftToken::Refund, ShiftToken::ExtraRefund],
	];
	let variant = (
		GameConfig { seats: 3, starting_chips: 6, early_reveal_on_all_stand: true, ..GameConfig::default() }
	);
	let mut state = GameState::new(variant, 77).expect("config");
	for (seat, tokens) in picks.iter().enumerate() {
		state.apply(seat as u8, Action::PickTokens { tokens: *tokens }).expect("pick");
	}
	set_hand(&mut state, 0, sand(1), blood(1));
	set_hand(&mut state, 1, sand(4), blood(5));
	set_hand(&mut state, 2, sand(2), blood(5));

	stand(&mut state, 0);
	stand(&mut state, 1);
	assert_eq!(state.phase, Phase::Turn, "two stands is not a full cycle yet");
	stand(&mut state, 2);
	assert!(matches!(state.phase, Phase::RoundEnd | Phase::GameOver), "all three stood in a row");
	assert!(state.last_round.is_some());
}

#[test]
fn early_reveal_variant_is_reset_by_a_draw_and_off_by_default() {
	let picks = vec![
		[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::ExtraRefund],
		[ShiftToken::Markdown, ShiftToken::Immunity, ShiftToken::Embargo],
	];
	// Variant off: standing through a full cycle does not reveal.
	let mut normal = custom(2, 6, &picks);
	set_hand(&mut normal, 0, sand(1), blood(2));
	set_hand(&mut normal, 1, sand(2), blood(4));
	stand(&mut normal, 0);
	stand(&mut normal, 1);
	assert_eq!(normal.phase, Phase::Turn);
	assert_eq!(normal.active, Some(0));
	assert_eq!(normal.consecutive_stands, 2);

	// Variant on: a draw resets the stand streak.
	let variant = (
		GameConfig { seats: 2, starting_chips: 6, early_reveal_on_all_stand: true, ..GameConfig::default() }
	);
	let mut state = GameState::new(variant, 78).expect("config");
	for (seat, tokens) in picks.iter().enumerate() {
		state.apply(seat as u8, Action::PickTokens { tokens: *tokens }).expect("pick");
	}
	set_hand(&mut state, 0, sand(1), blood(2));
	set_hand(&mut state, 1, sand(2), blood(4));
	stand(&mut state, 0);
	stand(&mut state, 1);
	assert!(matches!(
		state.phase,
		Phase::RoundEnd | Phase::GameOver,
	), "two stands = full cycle with 2 players");

	let mut variant2 = (
		GameConfig { seats: 3, starting_chips: 6, early_reveal_on_all_stand: true, ..GameConfig::default() }
	);
	variant2.seats = 3;
	let mut third = GameState::new(variant2, 79).expect("config");
	let picks_three = [
		PICKS[0],
		PICKS[1],
		PICKS[2],
	];
	for (seat, tokens) in picks_three.iter().enumerate() {
		third.apply(seat as u8, Action::PickTokens { tokens: *tokens }).expect("pick");
	}
	set_hand(&mut third, 0, sand(1), blood(2));
	set_hand(&mut third, 1, sand(2), blood(4));
	set_hand(&mut third, 2, sand(3), blood(5));
	stand(&mut third, 0);
	stand(&mut third, 1);
	third.apply(2, draw_action(Family::Sand, PileKind::Draw)).expect("draw breaks the streak");
	assert_eq!(third.consecutive_stands, 0);
	third.apply(2, Action::Discard { pick: DiscardPick::Drawn }).expect("discard");
	set_hand(&mut third, 2, sand(3), blood(5));
	assert_eq!(third.phase, Phase::Turn);
	stand(&mut third, 0);
	stand(&mut third, 1);
	assert_eq!(third.phase, Phase::Turn, "streak restarted after the draw");
	stand(&mut third, 2);
	assert!(matches!(third.phase, Phase::RoundEnd | Phase::GameOver));
}

#[test]
fn early_round_reveal_hands_over_to_next_round_correctly() {
	let variant = (
		GameConfig { seats: 2, starting_chips: 6, early_reveal_on_all_stand: true, ..GameConfig::default() }
	);
	let mut state = GameState::new(variant, 80).expect("config");
	for seat in 0..2u8 {
		state.apply(seat, Action::PickTokens { tokens: PICKS[seat as usize] }).expect("pick");
	}
	set_hand(&mut state, 0, sand(1), blood(1));
	set_hand(&mut state, 1, sand(2), blood(4));
	stand(&mut state, 0);
	stand(&mut state, 1);
	assert_eq!(state.phase, Phase::RoundEnd);
	assert!(state.players.iter().all(|player| player.turns_taken == 1), "revealed after one turn each");
	state.apply(0, Action::Continue).expect("continue");
	assert_eq!(state.round, 2);
	assert_eq!(state.players.iter().map(|p| p.turns_taken).collect::<Vec<u8>>(), vec![0, 0]);
}
