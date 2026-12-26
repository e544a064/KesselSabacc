use serde::Deserialize;
use serde::Serialize;

use crate::card::Card;
use crate::card::CardKind;
use crate::card::Family;
use crate::card::Hand;
use crate::card::full_family_deck;
use crate::error::RuleError;
use crate::rank::HandEvaluation;
use crate::rank::RankContext;
use crate::rank::evaluate_hand;
use crate::rng::Rng;
use crate::token::ShiftToken;

pub type PlayerId = u8;

pub const MIN_PLAYERS: usize = 2;
pub const MAX_PLAYERS: usize = 4;
pub const MIN_STARTING_CHIPS: u8 = 4;
pub const MAX_STARTING_CHIPS: u8 = 8;
pub const TURNS_PER_ROUND: u8 = 3;
pub const TOKENS_PER_PLAYER: usize = 3;
pub const DEFAULT_BUY_IN_CREDITS: u32 = 100;

/// Table settings chosen by the host before the game starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameConfig {
	pub seats: u8,
	pub starting_chips: u8,
	/// Variant: reveal immediately once every player has stood in a row, without drawing in between.
	pub early_reveal_on_all_stand: bool,
	/// Cosmetic buy-in per seat; the winner takes this pot of credits.
	pub buy_in_credits: u32,
}

impl Default for GameConfig {
	fn default() -> GameConfig {
		GameConfig {
			seats: 2,
			starting_chips: 6,
			early_reveal_on_all_stand: false,
			buy_in_credits: DEFAULT_BUY_IN_CREDITS,
		}
	}
}

impl GameConfig {
	pub fn validate(&self) -> Result<(), RuleError> {
		let seats = usize::from(self.seats);
		if !(MIN_PLAYERS..=MAX_PLAYERS).contains(&seats) {
			return Err(RuleError::InvalidConfig("seats must be between 2 and 4"));
		}
		if !(MIN_STARTING_CHIPS..=MAX_STARTING_CHIPS).contains(&self.starting_chips) {
			return Err(RuleError::InvalidConfig("starting chips must be between 4 and 8"));
		}
		Ok(())
	}

	pub fn credits_pot(&self) -> u32 {
		self.buy_in_credits.saturating_mul(u32::from(self.seats))
	}
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PileKind {
	Draw,
	Discard,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PileSource {
	pub family: Family,
	pub kind: PileKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiscardPick {
	/// Discard the card just drawn.
	Drawn,
	/// Keep the drawn card and discard the card of the same family from hand.
	FromHand,
}

/// Every choice a player (or bot) can make. The host validates each one with [`GameState::apply`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Action {
	PickTokens { tokens: [ShiftToken; 3] },
	PlayToken { token: ShiftToken, target: Option<PlayerId> },
	/// Pick one of the two shown dice (Prime Sabacc roll or an Imposter roll at reveal).
	ChooseDie { die: u8 },
	Draw { source: PileSource },
	Discard { pick: DiscardPick },
	Stand,
	/// Host-only: leave the round summary and deal the next round.
	Continue,
}

/// Two dice rolled for an Imposter card during the reveal. `player` picks one value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiceOffer {
	pub player: PlayerId,
	pub family: Family,
	pub dice: [u8; 2],
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Phase {
	/// Before round 1: every player secretly picks 3 shift tokens.
	TokenPick,
	/// The active player may play one token, then Draw or Stand.
	Turn,
	/// The active player drew `drawn` and must choose what to discard.
	Discard { drawn: Card, source: PileSource },
	/// Prime Sabacc was played; the active player picks one of the dice.
	TokenRoll { token: ShiftToken, dice: [u8; 2] },
	/// Hands are public. `offer.player` chooses one of the dice for their Imposter; then `remaining` follow.
	Reveal { offer: DiceOffer, remaining: Vec<(PlayerId, Family)> },
	/// Round is scored; the host continues to the next round.
	RoundEnd,
	GameOver,
}

/// Per-player state, all of it visible to the host (and redacted into `PlayerView` for clients).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerState {
	pub chips: u8,
	pub hand_pot: u8,
	pub hand: Option<Hand>,
	/// Unplayed shift tokens. Secret until played.
	pub tokens: Vec<ShiftToken>,
	pub played_tokens: Vec<ShiftToken>,
	pub picked: bool,
	pub eliminated: bool,
	pub turns_taken: u8,
	/// True when the player's most recent action this round was Stand ("in Stand").
	pub in_stand: bool,
}

/// Round-scoped effects. Everything except `embargoed` expires at the next reveal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Effects {
	pub markdown: bool,
	pub cook_books: bool,
	pub major_fraud: bool,
	pub prime_sabacc: Option<u8>,
	pub immune: Vec<bool>,
	/// A player flagged here must Stand on their next turn; persists across a reveal if needed.
	pub embargoed: Vec<bool>,
}

impl Effects {
	pub fn new(seats: usize) -> Effects {
		Effects {
			markdown: false,
			cook_books: false,
			major_fraud: false,
			prime_sabacc: None,
			immune: vec![false; seats],
			embargoed: vec![false; seats],
		}
	}

	pub fn rank_context(&self) -> RankContext {
		RankContext {
			markdown: self.markdown,
			cook_books: self.cook_books,
			prime_sabacc: self.prime_sabacc,
			major_fraud: self.major_fraud,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevealedPlayer {
	pub player: PlayerId,
	pub hand: Hand,
	pub evaluation: HandEvaluation,
	pub winner: bool,
	pub refund: u8,
	pub tax: u8,
	pub chips_after: u8,
}

/// Everything that happened at one reveal, kept for the round summary screen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoundSummary {
	pub round: u32,
	pub first_player: PlayerId,
	pub reveal_order: Vec<PlayerId>,
	pub players: Vec<RevealedPlayer>,
	pub winners: Vec<PlayerId>,
	pub eliminated_this_round: Vec<PlayerId>,
	pub effects: RankContext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum OutcomeReason {
	LastWithChips,
	AllEliminated,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameOutcome {
	pub winners: Vec<PlayerId>,
	pub reason: OutcomeReason,
	pub credits_pot: u32,
}

/// Public record of the latest shift token played, used to animate reveals and effects.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenPlayEvent {
	pub seq: u32,
	pub actor: PlayerId,
	pub token: ShiftToken,
	pub target: Option<PlayerId>,
	pub affected: Vec<PlayerId>,
	pub prime_value: Option<u8>,
}

/// Public record of the latest applied action, used for pacing and announcements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActionEvent {
	pub seq: u32,
	pub actor: PlayerId,
	pub kind: ActionEventKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ActionEventKind {
	/// Deliberately carries no token identities: picks stay secret.
	PickTokens,
	PlayToken { token: ShiftToken, target: Option<PlayerId> },
	ChooseDie { value: u8, prime: bool, family: Option<Family> },
	Draw { family: Family },
	Discard { card: Card },
	Stand,
	Continue,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyPiles {
	/// Face-down draw pile; the top card is the last element.
	pub draw: Vec<Card>,
	/// Face-up discard pile; the top card is the last element.
	pub discard: Vec<Card>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piles {
	pub families: [FamilyPiles; 2],
}

impl Piles {
	pub fn family(&self, family: Family) -> &FamilyPiles {
		&self.families[family.index()]
	}

	pub fn family_mut(&mut self, family: Family) -> &mut FamilyPiles {
		&mut self.families[family.index()]
	}
}

/// Complete authoritative game state. Pure data: no I/O, no async.
#[derive(Clone, Debug)]
pub struct GameState {
	pub(crate) config: GameConfig,
	pub(crate) round: u32,
	pub(crate) phase: Phase,
	pub(crate) players: Vec<PlayerState>,
	pub(crate) starting_player: PlayerId,
	pub(crate) active: Option<PlayerId>,
	pub(crate) piles: Piles,
	pub(crate) effects: Effects,
	pub(crate) turn_token_played: bool,
	pub(crate) turn_free_draw: bool,
	pub(crate) consecutive_stands: u8,
	/// Die value chosen for each seat's Sand/Blood Imposter at this round's reveal.
	pub(crate) imposter_values: Vec<[Option<u8>; 2]>,
	pub(crate) last_round: Option<RoundSummary>,
	pub(crate) last_token_play: Option<TokenPlayEvent>,
	pub(crate) token_play_seq: u32,
	pub(crate) last_action: Option<ActionEvent>,
	pub(crate) action_seq: u32,
	pub(crate) outcome: Option<GameOutcome>,
	pub(crate) rng: Rng,
}

impl GameState {
	pub fn new(config: GameConfig, seed: u64) -> Result<GameState, RuleError> {
		config.validate()?;
		let seats = usize::from(config.seats);
		let players = (
			(0..seats)
			. map(|_| PlayerState {
				chips: config.starting_chips,
				hand_pot: 0,
				hand: None,
				tokens: Vec::new(),
				played_tokens: Vec::new(),
				picked: false,
				eliminated: false,
				turns_taken: 0,
				in_stand: false,
			})
			. collect()
		);
		Ok(GameState {
			config,
			round: 0,
			phase: Phase::TokenPick,
			players,
			starting_player: 0,
			active: None,
			piles: Piles::default(),
			effects: Effects::new(seats),
			turn_token_played: false,
			turn_free_draw: false,
			consecutive_stands: 0,
			imposter_values: vec![[None, None]; seats],
			last_round: None,
			last_token_play: None,
			token_play_seq: 0,
			last_action: None,
			action_seq: 0,
			outcome: None,
			rng: Rng::from_seed(seed),
		})
	}

	pub fn config(&self) -> &GameConfig {
		&self.config
	}

	pub fn round(&self) -> u32 {
		self.round
	}

	pub fn phase(&self) -> &Phase {
		&self.phase
	}

	pub fn active(&self) -> Option<PlayerId> {
		self.active
	}

	pub fn starting_player(&self) -> PlayerId {
		self.starting_player
	}

	pub fn players(&self) -> &[PlayerState] {
		&self.players
	}

	pub fn player(&self, id: PlayerId) -> Option<&PlayerState> {
		self.players.get(id as usize)
	}

	pub fn piles(&self) -> &Piles {
		&self.piles
	}

	pub fn effects(&self) -> &Effects {
		&self.effects
	}

	pub fn last_round(&self) -> Option<&RoundSummary> {
		self.last_round.as_ref()
	}

	pub fn outcome(&self) -> Option<&GameOutcome> {
		self.outcome.as_ref()
	}

	pub fn consecutive_stands(&self) -> u8 {
		self.consecutive_stands
	}

	pub fn turn_token_played(&self) -> bool {
		self.turn_token_played
	}

	pub fn turn_free_draw(&self) -> bool {
		self.turn_free_draw
	}

	pub fn imposter_values(&self) -> &[[Option<u8>; 2]] {
		&self.imposter_values
	}

	/// Seats still in the game, in clockwise seat order.
	pub fn active_ids(&self) -> Vec<PlayerId> {
		self
		. players
		. iter()
		. enumerate()
		. filter(|(_, player)| !player.eliminated)
		. map(|(index, _)| index as PlayerId)
		. collect()
	}

	fn ensure_seat(&self, actor: PlayerId) -> Result<(), RuleError> {
		if usize::from(actor) >= self.players.len() {
			return Err(RuleError::NotAPlayer);
		}
		Ok(())
	}

	/// Apply an action atomically: if it is rejected, the state is untouched.
	pub fn apply(&mut self, actor: PlayerId, action: Action) -> Result<(), RuleError> {
		self.ensure_seat(actor)?;
		let kind = self.describe_action(actor, &action);
		let mut next = self.clone();
		next.apply_inner(actor, action)?;
		next.action_seq = next.action_seq.wrapping_add(1);
		next.last_action = Some(ActionEvent { seq: next.action_seq, actor, kind });
		*self = next;
		Ok(())
	}

	fn describe_action(&self, actor: PlayerId, action: &Action) -> ActionEventKind {
		match action {
			Action::PickTokens { .. } => ActionEventKind::PickTokens,
			Action::PlayToken { token, target } => ActionEventKind::PlayToken {
				token: *token,
				target: *target,
			},
			Action::ChooseDie { die } => match &self.phase {
				Phase::TokenRoll { dice, .. } => ActionEventKind::ChooseDie {
					value: dice.get(usize::from(*die)).copied().unwrap_or(0),
					prime: true,
					family: None,
				},
				Phase::Reveal { offer, .. } => ActionEventKind::ChooseDie {
					value: offer.dice.get(usize::from(*die)).copied().unwrap_or(0),
					prime: false,
					family: Some(offer.family),
				},
				_ => ActionEventKind::ChooseDie { value: 0, prime: false, family: None },
			},
			Action::Draw { source } => ActionEventKind::Draw { family: source.family },
			Action::Discard { pick } => {
				let card = match &self.phase {
					Phase::Discard { drawn, .. } => match pick {
						DiscardPick::Drawn => *drawn,
						DiscardPick::FromHand => (
							self
							. players
							. get(usize::from(actor))
							. and_then(|player| player.hand)
							. map(|hand| hand[drawn.family.index()])
							. unwrap_or(*drawn)
						),
					},
					_ => Card::number(Family::Sand, 1),
				};
				ActionEventKind::Discard { card }
			}
			Action::Stand => ActionEventKind::Stand,
			Action::Continue => ActionEventKind::Continue,
		}
	}

	fn apply_inner(&mut self, actor: PlayerId, action: Action) -> Result<(), RuleError> {
		self.ensure_seat(actor)?;
		match self.phase.clone() {
			Phase::TokenPick => self.apply_token_pick(actor, action),
			Phase::Turn => self.apply_turn(actor, action),
			Phase::Discard { drawn, .. } => self.apply_discard(actor, drawn, action),
			Phase::TokenRoll { dice, .. } => self.apply_token_roll(actor, dice, action),
			Phase::Reveal { offer, remaining } => self.apply_reveal(actor, offer, remaining, action),
			Phase::RoundEnd => self.apply_round_end(actor, action),
			Phase::GameOver => Err(RuleError::WrongPhase("the game is over")),
		}
	}

	fn apply_token_pick(&mut self, actor: PlayerId, action: Action) -> Result<(), RuleError> {
		let tokens = match action {
			Action::PickTokens { tokens } => tokens,
			_ => return Err(RuleError::WrongPhase("players are still picking shift tokens")),
		};
		{
			let player = &mut self.players[actor as usize];
			if player.picked || player.eliminated {
				return Err(RuleError::AlreadyPicked);
			}
		}
		let mut sorted = tokens.to_vec();
		sorted.sort();
		sorted.dedup();
		if sorted.len() != TOKENS_PER_PLAYER {
			return Err(RuleError::InvalidTokenPick);
		}
		{
			let player = &mut self.players[actor as usize];
			player.tokens = tokens.to_vec();
			player.picked = true;
		}
		if self.players.iter().all(|player| player.picked) {
			self.round = 1;
			self.starting_player = 0;
			self.deal_round();
		}
		Ok(())
	}

	fn apply_turn(&mut self, actor: PlayerId, action: Action) -> Result<(), RuleError> {
		if self.active != Some(actor) {
			return Err(RuleError::NotYourTurn);
		}
		match action {
			Action::PlayToken { token, target } => self.play_token(actor, token, target),
			Action::Draw { source } => self.draw(actor, source),
			Action::Stand => self.stand(actor),
			_ => Err(RuleError::WrongPhase("only Draw, Stand or one Shift Token can be played now")),
		}
	}

	fn consume_token(&mut self, actor: PlayerId, token: ShiftToken) {
		let player = &mut self.players[actor as usize];
		if let Some(position) = player.tokens.iter().position(|held| *held == token) {
			player.tokens.remove(position);
		}
		player.played_tokens.push(token);
		self.turn_token_played = true;
	}

	fn record_token_play(
		&mut self,
		actor: PlayerId,
		token: ShiftToken,
		target: Option<PlayerId>,
		affected: Vec<PlayerId>,
	) {
		self.token_play_seq = self.token_play_seq.wrapping_add(1);
		self.last_token_play = Some(TokenPlayEvent {
			seq: self.token_play_seq,
			actor,
			token,
			target,
			affected,
			prime_value: None,
		});
	}

	fn is_valid_target(&self, actor: PlayerId, token: ShiftToken, target: PlayerId) -> bool {
		if !token.requires_target() {
			return false;
		}
		let target_seat = target as usize;
		if target_seat >= self.players.len() {
			return false;
		}
		let target_player = &self.players[target_seat];
		if target_player.eliminated {
			return false;
		}
		if target == actor {
			if !token.target_may_be_self() {
				return false;
			}
		} else if self.effects.immune[target_seat] {
			return false;
		}
		if token == ShiftToken::TargetAudit && !target_player.in_stand {
			return false;
		}
		true
	}

	fn valid_targets(&self, actor: PlayerId, token: ShiftToken) -> Vec<PlayerId> {
		let mut targets = Vec::new();
		for seat in 0..self.players.len() as PlayerId {
			if self.is_valid_target(actor, token, seat) {
				targets.push(seat);
			}
		}
		targets
	}

	fn play_token(
		&mut self,
		actor: PlayerId,
		token: ShiftToken,
		target: Option<PlayerId>,
	) -> Result<(), RuleError> {
		if self.turn_token_played {
			return Err(RuleError::TokenAlreadyPlayedThisTurn);
		}
		if !self.players[actor as usize].tokens.contains(&token) {
			return Err(RuleError::TokenNotOwned);
		}
		if token.rolls_on_play() {
			if target.is_some() {
				return Err(RuleError::InvalidTarget);
			}
			self.consume_token(actor, token);
			let dice = self.rng.roll_pair();
			self.phase = Phase::TokenRoll { token, dice };
			self.record_token_play(actor, token, None, Vec::new());
			return Ok(());
		}
		if token.requires_target() {
			let target = target.ok_or(RuleError::InvalidTarget)?;
			if !self.is_valid_target(actor, token, target) {
				return Err(RuleError::InvalidTarget);
			}
		} else if target.is_some() {
			return Err(RuleError::InvalidTarget);
		}
		let seats = self.players.len();
		let actor_seat = actor as usize;
		let event_target = match token {
			ShiftToken::Embargo => self.next_active_after(actor),
			_ => target,
		};
		let affected: Vec<PlayerId> = match token {
			ShiftToken::FreeDraw
			| ShiftToken::Refund
			| ShiftToken::ExtraRefund
			| ShiftToken::Immunity => vec![actor],
			ShiftToken::GeneralTariff => (
				(0..seats)
				. filter(|seat| *seat != actor_seat && self.can_be_taxed(*seat))
				. map(|seat| seat as PlayerId)
				. collect()
			),
			ShiftToken::TargetTariff
			| ShiftToken::TargetAudit
			| ShiftToken::Exhaustion
			| ShiftToken::DirectTransaction => target.into_iter().collect(),
			ShiftToken::Embargo => (
				event_target
				. into_iter()
				. filter(|next| !self.effects.immune[usize::from(*next)])
				. collect()
			),
			ShiftToken::GeneralAudit => (
				(0..seats)
				. filter(|seat| (
					*seat != actor_seat
					&& self.can_be_taxed(*seat)
					&& self.players[*seat].in_stand
				))
				. map(|seat| seat as PlayerId)
				. collect()
			),
			ShiftToken::Embezzlement => (
				(0..seats)
				. filter(|seat| (
					*seat != actor_seat
					&& self.can_be_taxed(*seat)
					&& self.players[*seat].hand_pot > 0
				))
				. map(|seat| seat as PlayerId)
				. collect()
			),
			ShiftToken::Markdown
			| ShiftToken::CookTheBooks
			| ShiftToken::MajorFraud
			| ShiftToken::PrimeSabacc => Vec::new(),
		};
		self.consume_token(actor, token);
		self.apply_token_effect(actor, token, target)?;
		self.record_token_play(actor, token, event_target, affected);
		Ok(())
	}

	fn apply_token_effect(
		&mut self,
		actor: PlayerId,
		token: ShiftToken,
		target: Option<PlayerId>,
	) -> Result<(), RuleError> {
		let seats = self.players.len();
		let actor_seat = actor as usize;
		match token {
			ShiftToken::FreeDraw => self.turn_free_draw = true,
			ShiftToken::Refund | ShiftToken::ExtraRefund => {
				let limit = if token == ShiftToken::Refund { 2 } else { 3 };
				let player = &mut self.players[actor_seat];
				let moved = limit.min(player.hand_pot);
				player.hand_pot -= moved;
				player.chips = player.chips.saturating_add(moved);
			}
			ShiftToken::GeneralTariff => {
				for seat in 0..seats {
					if seat == actor_seat || !self.can_be_taxed(seat) {
						continue;
					}
					self.players[seat].chips = self.players[seat].chips.saturating_sub(1);
				}
			}
			ShiftToken::TargetTariff => {
				if let Some(target) = target {
					self.players[target as usize].chips =
						self.players[target as usize].chips.saturating_sub(2);
				}
			}
			ShiftToken::GeneralAudit => {
				for seat in 0..seats {
					if (
						seat == actor_seat
						|| !self.can_be_taxed(seat)
						|| !self.players[seat].in_stand
					) {
						continue;
					}
					self.players[seat].chips = self.players[seat].chips.saturating_sub(2);
				}
			}
			ShiftToken::TargetAudit => {
				if let Some(target) = target {
					self.players[target as usize].chips =
						self.players[target as usize].chips.saturating_sub(3);
				}
			}
			ShiftToken::Embezzlement => {
				let mut gained = 0u8;
				for seat in 0..seats {
					if seat == actor_seat || !self.can_be_taxed(seat) {
						continue;
					}
					if self.players[seat].hand_pot > 0 {
						self.players[seat].hand_pot -= 1;
						gained = gained.saturating_add(1);
					}
				}
				let pot = &mut self.players[actor_seat].hand_pot;
				*pot = pot.saturating_add(gained);
			}
			ShiftToken::Embargo => {
				if let Some(next) = self.next_active_after(actor) {
					let next_seat = next as usize;
					if !self.effects.immune[next_seat] {
						self.effects.embargoed[next_seat] = true;
					}
				}
			}
			ShiftToken::Immunity => self.effects.immune[actor_seat] = true,
			ShiftToken::Markdown => self.effects.markdown = true,
			ShiftToken::CookTheBooks => self.effects.cook_books = true,
			ShiftToken::MajorFraud => self.effects.major_fraud = true,
			ShiftToken::Exhaustion => {
				if let Some(target) = target {
					self.exhaust_player(target as usize)?;
				}
			}
			ShiftToken::DirectTransaction => {
				if let Some(target) = target {
					let target_seat = target as usize;
					let actor_hand = self.players[actor_seat].hand.take();
					let target_hand = self.players[target_seat].hand.take();
					self.players[actor_seat].hand = target_hand;
					self.players[target_seat].hand = actor_hand;
				}
			}
			ShiftToken::PrimeSabacc => {}
		}
		Ok(())
	}

	/// A player can be hit by opponents' Stock/Tax/Trick tokens unless eliminated or immune.
	fn can_be_taxed(&self, seat: usize) -> bool {
		!self.players[seat].eliminated && !self.effects.immune[seat]
	}

	fn exhaust_player(&mut self, seat: usize) -> Result<(), RuleError> {
		if let Some(hand) = self.players[seat].hand.take() {
			for card in hand {
				self.piles.family_mut(card.family).discard.push(card);
			}
		}
		let sand = self.take_card(PileSource { family: Family::Sand, kind: PileKind::Draw })?;
		let blood = self.take_card(PileSource { family: Family::Blood, kind: PileKind::Draw })?;
		self.players[seat].hand = Some([sand, blood]);
		Ok(())
	}

	fn draw(&mut self, actor: PlayerId, source: PileSource) -> Result<(), RuleError> {
		let seat = actor as usize;
		if self.effects.embargoed[seat] {
			return Err(RuleError::MustStand);
		}
		let cost: u8 = if self.turn_free_draw { 0 } else { 1 };
		{
			let player = &mut self.players[seat];
			if player.chips < cost {
				return Err(RuleError::NotEnoughChips);
			}
			player.chips -= cost;
			player.hand_pot = player.hand_pot.saturating_add(cost);
		}
		self.turn_free_draw = false;
		let drawn = self.take_card(source)?;
		self.consecutive_stands = 0;
		self.phase = Phase::Discard { drawn, source };
		Ok(())
	}

	fn stand(&mut self, actor: PlayerId) -> Result<(), RuleError> {
		self.finish_turn(actor, true)
	}

	fn take_card(&mut self, source: PileSource) -> Result<Card, RuleError> {
		if source.kind == PileKind::Draw {
			let piles = self.piles.family_mut(source.family);
			if piles.draw.is_empty() && !piles.discard.is_empty() {
				let mut recycled = std::mem::take(&mut piles.discard);
				self.rng.shuffle(&mut recycled);
				piles.draw = recycled;
			}
		}
		let piles = self.piles.family_mut(source.family);
		let pile = match source.kind {
			PileKind::Draw => &mut piles.draw,
			PileKind::Discard => &mut piles.discard,
		};
		pile.pop().ok_or(RuleError::PileEmpty)
	}

	fn apply_discard(&mut self, actor: PlayerId, drawn: Card, action: Action) -> Result<(), RuleError> {
		if self.active != Some(actor) {
			return Err(RuleError::NotYourTurn);
		}
		let pick = match action {
			Action::Discard { pick } => pick,
			_ => return Err(RuleError::WrongPhase("choose which card to discard")),
		};
		let family = drawn.family;
		match pick {
			DiscardPick::Drawn => {
				self.piles.family_mut(family).discard.push(drawn);
			}
			DiscardPick::FromHand => {
				let hand = (
					self.players[actor as usize]
					. hand
					. as_mut()
					. ok_or(RuleError::WrongPhase("active player has no hand"))?
				);
				let slot = &mut hand[family.index()];
				let old = *slot;
				*slot = drawn;
				self.piles.family_mut(family).discard.push(old);
			}
		}
		self.finish_turn(actor, false)
	}

	fn finish_turn(&mut self, actor: PlayerId, stood: bool) -> Result<(), RuleError> {
		let seat = actor as usize;
		{
			let player = &mut self.players[seat];
			player.turns_taken = player.turns_taken.saturating_add(1);
			player.in_stand = stood;
		}
		if stood {
			self.consecutive_stands = self.consecutive_stands.saturating_add(1);
			self.effects.embargoed[seat] = false;
		} else {
			self.consecutive_stands = 0;
		}
		self.turn_token_played = false;
		self.turn_free_draw = false;

		let active = self.active_ids();
		let all_done = (
			active
			. iter()
			. all(|id| self.players[*id as usize].turns_taken >= TURNS_PER_ROUND)
		);
		let early = (
			self.config.early_reveal_on_all_stand
			&& usize::from(self.consecutive_stands) >= active.len()
		);
		if all_done || early {
			self.begin_reveal();
		} else {
			self.active = self.next_active_after(actor);
			self.phase = Phase::Turn;
		}
		Ok(())
	}

	fn next_active_after(&self, actor: PlayerId) -> Option<PlayerId> {
		let seats = self.players.len();
		if seats == 0 {
			return None;
		}
		for step in 1..=seats {
			let seat = (usize::from(actor) + step) % seats;
			if !self.players[seat].eliminated {
				return Some(seat as PlayerId);
			}
		}
		None
	}

	fn apply_token_roll(&mut self, actor: PlayerId, dice: [u8; 2], action: Action) -> Result<(), RuleError> {
		if self.active != Some(actor) {
			return Err(RuleError::NotYourTurn);
		}
		let die = match action {
			Action::ChooseDie { die } => die,
			_ => return Err(RuleError::WrongPhase("choose one of the rolled dice")),
		};
		let value = *dice.get(die as usize).ok_or(RuleError::BadDieIndex)?;
		if let Some(event) = &mut self.last_token_play {
			if event.token == ShiftToken::PrimeSabacc && event.prime_value.is_none() {
				event.prime_value = Some(value);
			}
		}
		self.effects.prime_sabacc = Some(value);
		self.phase = Phase::Turn;
		Ok(())
	}

	fn apply_reveal(
		&mut self,
		actor: PlayerId,
		offer: DiceOffer,
		remaining: Vec<(PlayerId, Family)>,
		action: Action,
	) -> Result<(), RuleError> {
		if offer.player != actor {
			return Err(RuleError::NotYourTurn);
		}
		let die = match action {
			Action::ChooseDie { die } => die,
			_ => return Err(RuleError::WrongPhase("choose one of the rolled dice")),
		};
		let value = *offer.dice.get(die as usize).ok_or(RuleError::BadDieIndex)?;
		self.imposter_values[actor as usize][offer.family.index()] = Some(value);
		if remaining.is_empty() {
			self.complete_reveal();
			return Ok(());
		}
		let mut queue = remaining;
		let (player, family) = queue.remove(0);
		let dice = self.rng.roll_pair();
		self.active = Some(player);
		self.phase = Phase::Reveal { offer: DiceOffer { player, family, dice }, remaining: queue };
		Ok(())
	}

	fn begin_reveal(&mut self) {
		let active = self.active_ids();
		let mut queue: Vec<(PlayerId, Family)> = Vec::new();
		if !self.effects.major_fraud {
			let start = (
				active
				. iter()
				. position(|id| *id == self.starting_player)
				. unwrap_or(0)
			);
			for offset in 0..active.len() {
				let player = active[(start + offset) % active.len()];
				for family in Family::ALL {
					if let Some(hand) = self.players[player as usize].hand {
						if hand[family.index()].kind == CardKind::Imposter {
							queue.push((player, family));
						}
					}
				}
			}
		}
		if queue.is_empty() {
			self.complete_reveal();
			return;
		}
		let (player, family) = queue.remove(0);
		let dice = self.rng.roll_pair();
		self.active = Some(player);
		self.phase = Phase::Reveal { offer: DiceOffer { player, family, dice }, remaining: queue };
	}

	fn complete_reveal(&mut self) {
		let active = self.active_ids();
		let ctx = self.effects.rank_context();
		let reveal_order = active.clone();
		let mut evaluations: Vec<(PlayerId, Hand, HandEvaluation)> = Vec::new();
		for id in &active {
			let hand = self.players[*id as usize].hand.expect("active player has a hand");
			let evaluation = (
				evaluate_hand(&hand, &self.imposter_values[*id as usize], &ctx)
				. expect("every Imposter has a die value or Major Fraud is active")
			);
			evaluations.push((*id, hand, evaluation));
		}
		let best = (
			evaluations
			. iter()
			. map(|(_, _, evaluation)| evaluation.strength)
			. max()
			. unwrap_or([0; 4])
		);
		let round_winners: Vec<PlayerId> = (
			evaluations
			. iter()
			. filter(|(_, _, evaluation)| evaluation.strength == best)
			. map(|(id, _, _)| *id)
			. collect()
		);
		let mut revealed: Vec<RevealedPlayer> = Vec::new();
		for (id, hand, evaluation) in &evaluations {
			let seat = *id as usize;
			let winner = round_winners.contains(id);
			let refund = if winner { self.players[seat].hand_pot } else { 0 };
			let tax = if winner { 0 } else { evaluation.kind.losing_tax() };
			let after_refund = self.players[seat].chips.saturating_add(refund);
			let chips_after = after_refund.saturating_sub(tax);
			{
				let player = &mut self.players[seat];
				player.chips = chips_after;
				player.hand_pot = 0;
			}
			revealed.push(RevealedPlayer {
				player: *id,
				hand: *hand,
				evaluation: *evaluation,
				winner,
				refund,
				tax,
				chips_after,
			});
		}

		let mut eliminated_this_round = Vec::new();
		for id in &active {
			let player = &mut self.players[*id as usize];
			if player.chips == 0 && !player.eliminated {
				player.eliminated = true;
				eliminated_this_round.push(*id);
			}
		}
		for seat in 0..self.players.len() {
			if self.players[seat].eliminated {
				self.effects.embargoed[seat] = false;
			}
		}

		let remaining: Vec<PlayerId> = (
			active
			. iter()
			. copied()
			. filter(|id| self.players[*id as usize].chips > 0)
			. collect()
		);
		let summary = RoundSummary {
			round: self.round,
			first_player: self.starting_player,
			reveal_order,
			players: revealed,
			winners: round_winners.clone(),
			eliminated_this_round,
			effects: ctx,
		};
		self.last_round = Some(summary);

		// Round-scoped effects expire at the reveal. Embargo persists until its target stands.
		self.effects.markdown = false;
		self.effects.cook_books = false;
		self.effects.major_fraud = false;
		self.effects.prime_sabacc = None;
		for flag in &mut self.effects.immune {
			*flag = false;
		}
		self.turn_token_played = false;
		self.turn_free_draw = false;
		self.consecutive_stands = 0;

		if remaining.len() == 1 {
			self.outcome = Some(GameOutcome {
				winners: remaining,
				reason: OutcomeReason::LastWithChips,
				credits_pot: self.config.credits_pot(),
			});
			self.phase = Phase::GameOver;
			self.active = None;
		} else if remaining.is_empty() {
			self.outcome = Some(GameOutcome {
				winners: round_winners,
				reason: OutcomeReason::AllEliminated,
				credits_pot: self.config.credits_pot(),
			});
			self.phase = Phase::GameOver;
			self.active = None;
		} else {
			self.phase = Phase::RoundEnd;
			self.active = None;
		}
	}

	fn apply_round_end(&mut self, actor: PlayerId, action: Action) -> Result<(), RuleError> {
		if action != Action::Continue {
			return Err(RuleError::WrongPhase("the round is over; continue to the next round"));
		}
		if actor != 0 {
			return Err(RuleError::HostOnly);
		}
		let active = self.active_ids();
		if active.len() < MIN_PLAYERS {
			return Err(RuleError::WrongPhase("the game is over"));
		}
		self.starting_player = (
			self
			. next_active_after(self.starting_player)
			. ok_or(RuleError::WrongPhase("no next player"))?
		);
		self.round += 1;
		self.deal_round();
		Ok(())
	}

	fn deal_round(&mut self) {
		self.piles = Piles::default();
		for family in Family::ALL {
			let mut deck = full_family_deck(family);
			self.rng.shuffle(&mut deck);
			self.piles.family_mut(family).draw = deck;
		}
		for player in &mut self.players {
			player.hand = None;
		}
		let active = self.active_ids();
		for id in &active {
			let sand = self.piles.family_mut(Family::Sand).draw.pop().expect("fresh Sand deck");
			let blood = self.piles.family_mut(Family::Blood).draw.pop().expect("fresh Blood deck");
			let player = &mut self.players[*id as usize];
			player.hand = Some([sand, blood]);
			player.hand_pot = 0;
			player.turns_taken = 0;
			player.in_stand = false;
		}
		for family in Family::ALL {
			let flipped = self.piles.family_mut(family).draw.pop().expect("fresh deck");
			self.piles.family_mut(family).discard.push(flipped);
		}
		self.effects.markdown = false;
		self.effects.cook_books = false;
		self.effects.major_fraud = false;
		self.effects.prime_sabacc = None;
		for flag in &mut self.effects.immune {
			*flag = false;
		}
		for values in &mut self.imposter_values {
			*values = [None, None];
		}
		self.turn_token_played = false;
		self.turn_free_draw = false;
		self.consecutive_stands = 0;
		self.phase = Phase::Turn;
		self.active = Some(self.starting_player);
	}

	/// All actions `actor` may legally take in the current state. Used by UIs and bots.
	pub fn legal_actions(&self, actor: PlayerId) -> Vec<Action> {
		let mut actions = Vec::new();
		let seat = actor as usize;
		if seat >= self.players.len() {
			return actions;
		}
		match &self.phase {
			Phase::TokenPick => {}
			Phase::Turn => {
				if self.active != Some(actor) {
					return actions;
				}
				if !self.turn_token_played {
					for token in &self.players[seat].tokens {
						if token.requires_target() {
							for target in self.valid_targets(actor, *token) {
								actions.push(Action::PlayToken {
									token: *token,
									target: Some(target),
								});
							}
						} else {
							actions.push(Action::PlayToken { token: *token, target: None });
						}
					}
				}
				if !self.effects.embargoed[seat] {
					let can_pay = self.turn_free_draw || self.players[seat].chips >= 1;
					if can_pay {
						for source in self.draw_sources() {
							actions.push(Action::Draw { source });
						}
					}
				}
				actions.push(Action::Stand);
			}
			Phase::Discard { .. } => {
				if self.active == Some(actor) {
					actions.push(Action::Discard { pick: DiscardPick::Drawn });
					actions.push(Action::Discard { pick: DiscardPick::FromHand });
				}
			}
			Phase::TokenRoll { .. } => {
				if self.active == Some(actor) {
					actions.push(Action::ChooseDie { die: 0 });
					actions.push(Action::ChooseDie { die: 1 });
				}
			}
			Phase::Reveal { offer, .. } => {
				if offer.player == actor {
					actions.push(Action::ChooseDie { die: 0 });
					actions.push(Action::ChooseDie { die: 1 });
				}
			}
			Phase::RoundEnd => {
				if actor == 0 {
					actions.push(Action::Continue);
				}
			}
			Phase::GameOver => {}
		}
		actions
	}

	fn draw_sources(&self) -> Vec<PileSource> {
		let mut sources = Vec::new();
		for family in Family::ALL {
			let piles = self.piles.family(family);
			let draw_available = !piles.draw.is_empty() || !piles.discard.is_empty();
			if draw_available {
				sources.push(PileSource { family, kind: PileKind::Draw });
			}
			if !piles.discard.is_empty() {
				sources.push(PileSource { family, kind: PileKind::Discard });
			}
		}
		sources
	}
}

#[cfg(test)]
mod tests;
