use serde::Deserialize;
use serde::Serialize;

use crate::card::Card;
use crate::card::Family;
use crate::card::Hand;
use crate::game::Action;
use crate::game::ActionEvent;
use crate::game::DiceOffer;
use crate::game::GameConfig;
use crate::game::GameOutcome;
use crate::game::GameState;
use crate::game::Phase;
use crate::game::PileKind;
use crate::game::PileSource;
use crate::game::PlayerId;
use crate::game::RoundSummary;
use crate::game::TokenPlayEvent;
use crate::rank::RankContext;
use crate::token::ShiftToken;

/// Public information about one seat. Opponents' hands and unplayed tokens are never included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicPlayer {
	pub player: PlayerId,
	pub chips: u8,
	pub hand_pot: u8,
	pub eliminated: bool,
	pub turns_taken: u8,
	/// True when the player's latest action this round was Stand (counts for audits).
	pub in_stand: bool,
	/// Tokens already played this game, in order. Public.
	pub played_tokens: Vec<ShiftToken>,
	/// How many tokens the player still holds (identity stays secret).
	pub tokens_left: u8,
	pub picked: bool,
	/// Set only while hands are publicly revealed (Reveal / RoundEnd phases).
	pub hand: Option<Hand>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyPileView {
	pub draw_count: u16,
	pub discard_count: u16,
	pub discard_top: Option<Card>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PileView {
	pub sand: FamilyPileView,
	pub blood: FamilyPileView,
}

impl PileView {
	pub fn family(&self, family: Family) -> &FamilyPileView {
		match family {
			Family::Sand => &self.sand,
			Family::Blood => &self.blood,
		}
	}
}

/// Public view of the round-long effects. `immune` and `embargoed` are per seat.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicEffects {
	pub markdown: bool,
	pub cook_books: bool,
	pub major_fraud: bool,
	pub prime_sabacc: Option<u8>,
	pub immune: Vec<bool>,
	pub embargoed: Vec<bool>,
}

impl PublicEffects {
	pub fn rank_context(&self) -> RankContext {
		RankContext {
			markdown: self.markdown,
			cook_books: self.cook_books,
			prime_sabacc: self.prime_sabacc,
			major_fraud: self.major_fraud,
		}
	}
}

/// Phase as shown to a client; contains no secret information (a card drawn from a
/// face-down pile is only exposed through `PlayerView::pending_draw` for its owner).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewPhase {
	TokenPick,
	Turn,
	Discard { family: Family, source: PileSource },
	TokenRoll { token: ShiftToken, dice: [u8; 2] },
	Reveal,
	RoundEnd,
	GameOver,
}

/// Everything one player is allowed to know, plus the actions they may take right now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerView {
	pub you: PlayerId,
	pub config: GameConfig,
	pub round: u32,
	pub phase: ViewPhase,
	pub active: Option<PlayerId>,
	pub starting_player: PlayerId,
	pub players: Vec<PublicPlayer>,
	pub your_hand: Option<Hand>,
	pub your_tokens: Vec<ShiftToken>,
	pub your_picked: bool,
	pub piles: PileView,
	/// The card currently awaiting a discard decision. Visible to its owner, and to everyone
	/// when it came from a face-up discard pile.
	pub pending_draw: Option<Card>,
	pub effects: PublicEffects,
	/// Present during `ViewPhase::Reveal`: the player whose Imposter is being rolled for.
	pub dice_offer: Option<DiceOffer>,
	pub imposter_values: Vec<[Option<u8>; 2]>,
	pub turn_token_played: bool,
	pub turn_free_draw: bool,
	pub consecutive_stands: u8,
	pub last_round: Option<RoundSummary>,
	pub last_token_play: Option<TokenPlayEvent>,
	pub last_action: Option<ActionEvent>,
	pub outcome: Option<GameOutcome>,
	/// Fully instantiated legal actions for `you` in this state.
	pub legal: Vec<Action>,
}

impl PlayerView {
	pub fn me(&self) -> &PublicPlayer {
		&self.players[self.you as usize]
	}

	pub fn player(&self, id: PlayerId) -> Option<&PublicPlayer> {
		self.players.get(id as usize)
	}

	pub fn is_my_turn(&self) -> bool {
		self.active == Some(self.you)
	}

	pub fn can_continue(&self) -> bool {
		self.legal.iter().any(|action| *action == Action::Continue)
	}

	pub fn legal_draw(&self, source: PileSource) -> bool {
		self.legal.iter().any(|action| *action == Action::Draw { source })
	}
}

impl GameState {
	/// Redacted snapshot for one seat. This is the only game information a client or bot receives.
	pub fn view_for(&self, viewer: PlayerId) -> Option<PlayerView> {
		let viewer_seat = viewer as usize;
		if viewer_seat >= self.players.len() {
			return None;
		}
		let public_hands = matches!(self.phase, Phase::Reveal { .. } | Phase::RoundEnd);
		let mut players = Vec::with_capacity(self.players.len());
		for (seat, player) in self.players.iter().enumerate() {
			players.push(PublicPlayer {
				player: seat as PlayerId,
				chips: player.chips,
				hand_pot: player.hand_pot,
				eliminated: player.eliminated,
				turns_taken: player.turns_taken,
				in_stand: player.in_stand,
				played_tokens: player.played_tokens.clone(),
				tokens_left: player.tokens.len() as u8,
				picked: player.picked,
				hand: if public_hands { player.hand } else { None },
			});
		}
		let (phase, dice_offer) = match &self.phase {
			Phase::TokenPick => (ViewPhase::TokenPick, None),
			Phase::Turn => (ViewPhase::Turn, None),
			Phase::Discard { drawn, source } => {
				(ViewPhase::Discard { family: drawn.family, source: *source }, None)
			}
			Phase::TokenRoll { token, dice } => {
				(ViewPhase::TokenRoll { token: *token, dice: *dice }, None)
			}
			Phase::Reveal { offer, .. } => (ViewPhase::Reveal, Some(*offer)),
			Phase::RoundEnd => (ViewPhase::RoundEnd, None),
			Phase::GameOver => (ViewPhase::GameOver, None),
		};
		let pending_draw = match &self.phase {
			Phase::Discard { drawn, source } => {
				let visible = source.kind == PileKind::Discard || self.active == Some(viewer);
				if visible { Some(*drawn) } else { None }
			}
			_ => None,
		};
		let pile_view = |family: Family| {
			let piles = self.piles.family(family);
			FamilyPileView {
				draw_count: piles.draw.len() as u16,
				discard_count: piles.discard.len() as u16,
				discard_top: piles.discard.last().copied(),
			}
		};
		let effects = PublicEffects {
			markdown: self.effects.markdown,
			cook_books: self.effects.cook_books,
			major_fraud: self.effects.major_fraud,
			prime_sabacc: self.effects.prime_sabacc,
			immune: self.effects.immune.clone(),
			embargoed: self.effects.embargoed.clone(),
		};
		let me = &self.players[viewer_seat];
		Some(PlayerView {
			you: viewer,
			config: self.config,
			round: self.round,
			phase,
			active: self.active,
			starting_player: self.starting_player,
			players,
			your_hand: me.hand,
			your_tokens: me.tokens.clone(),
			your_picked: me.picked,
			piles: PileView {
				sand: pile_view(Family::Sand),
				blood: pile_view(Family::Blood),
			},
			pending_draw,
			effects,
			dice_offer,
			imposter_values: self.imposter_values.clone(),
			turn_token_played: self.turn_token_played,
			turn_free_draw: self.turn_free_draw,
			consecutive_stands: self.consecutive_stands,
			last_round: self.last_round.clone(),
			last_token_play: self.last_token_play.clone(),
			last_action: self.last_action,
			outcome: self.outcome.clone(),
			legal: self.legal_actions(viewer),
		})
	}
}
