use serde::Deserialize;
use serde::Serialize;

/// The 16 shift tokens from the v4 rules.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum ShiftToken {
	FreeDraw,
	Refund,
	ExtraRefund,
	GeneralTariff,
	TargetTariff,
	Embargo,
	Markdown,
	Immunity,
	GeneralAudit,
	TargetAudit,
	MajorFraud,
	Embezzlement,
	CookTheBooks,
	Exhaustion,
	DirectTransaction,
	PrimeSabacc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TokenKind {
	Stock,
	Tax,
	Fix,
	Trick,
}

impl TokenKind {
	pub fn name(self) -> &'static str {
		match self {
			TokenKind::Stock => "Stock",
			TokenKind::Tax => "Tax",
			TokenKind::Fix => "Fix",
			TokenKind::Trick => "Trick",
		}
	}
}

impl ShiftToken {
	pub const ALL: [ShiftToken; 16] = [
		ShiftToken::FreeDraw,
		ShiftToken::Refund,
		ShiftToken::ExtraRefund,
		ShiftToken::GeneralTariff,
		ShiftToken::TargetTariff,
		ShiftToken::Embargo,
		ShiftToken::Markdown,
		ShiftToken::Immunity,
		ShiftToken::GeneralAudit,
		ShiftToken::TargetAudit,
		ShiftToken::MajorFraud,
		ShiftToken::Embezzlement,
		ShiftToken::CookTheBooks,
		ShiftToken::Exhaustion,
		ShiftToken::DirectTransaction,
		ShiftToken::PrimeSabacc,
	];

	pub fn name(self) -> &'static str {
		match self {
			ShiftToken::FreeDraw => "Free Draw",
			ShiftToken::Refund => "Refund",
			ShiftToken::ExtraRefund => "Extra Refund",
			ShiftToken::GeneralTariff => "General Tariff",
			ShiftToken::TargetTariff => "Target Tariff",
			ShiftToken::Embargo => "Embargo",
			ShiftToken::Markdown => "Markdown",
			ShiftToken::Immunity => "Immunity",
			ShiftToken::GeneralAudit => "General Audit",
			ShiftToken::TargetAudit => "Target Audit",
			ShiftToken::MajorFraud => "Major Fraud",
			ShiftToken::Embezzlement => "Embezzlement",
			ShiftToken::CookTheBooks => "Cook the Books",
			ShiftToken::Exhaustion => "Exhaustion",
			ShiftToken::DirectTransaction => "Direct Transaction",
			ShiftToken::PrimeSabacc => "Prime Sabacc",
		}
	}

	pub fn description(self) -> &'static str {
		match self {
			ShiftToken::FreeDraw => "Avoid the draw fee this turn: draw a card without paying a chip.",
			ShiftToken::Refund => "Return up to 2 chips from your hand pot to your stock.",
			ShiftToken::ExtraRefund => "Return up to 3 chips from your hand pot to your stock.",
			ShiftToken::GeneralTariff => "Every other player is taxed 1 chip.",
			ShiftToken::TargetTariff => "Choose a player: they are taxed 2 chips.",
			ShiftToken::Embargo => {
				"The next player must stand on their next turn (they may still play a token)."
			}
			ShiftToken::Markdown => {
				"Sylop counts as 0 until the next reveal: Sylop + number is not a pair (difference = number), Pure Sabacc (0/0) stays the best pair."
			}
			ShiftToken::Immunity => {
				"Until the next reveal you are immune to other players' Stock, Tax and Trick token effects. Fix tokens still apply."
			}
			ShiftToken::GeneralAudit => "Every other player in Stand is taxed 2 chips.",
			ShiftToken::TargetAudit => "Choose a player in Stand: they are taxed 3 chips.",
			ShiftToken::MajorFraud => {
				"Imposters count as 6 until the next reveal (no dice are rolled for them)."
			}
			ShiftToken::Embezzlement => "Take 1 chip from every other player's hand pot and add it to yours.",
			ShiftToken::CookTheBooks => "Sabacc pair ranks are inverted until the next reveal: 6/6 is best, Pure Sabacc is worst. Pairs still beat non-pairs.",
			ShiftToken::Exhaustion => {
				"Choose a player: they discard their hand and draw a new one (one card from each family)."
			}
			ShiftToken::DirectTransaction => "Choose another player and trade hands with them.",
			ShiftToken::PrimeSabacc => "Roll two dice and pick one value. That pair becomes the best Sabacc until the next reveal, below Pure Sabacc.",
		}
	}

	pub fn kind(self) -> TokenKind {
		match self {
			ShiftToken::FreeDraw
			| ShiftToken::Refund
			| ShiftToken::ExtraRefund
			| ShiftToken::Embezzlement => TokenKind::Stock,
			ShiftToken::GeneralTariff
			| ShiftToken::TargetTariff
			| ShiftToken::GeneralAudit
			| ShiftToken::TargetAudit => TokenKind::Tax,
			ShiftToken::Markdown
			| ShiftToken::CookTheBooks
			| ShiftToken::MajorFraud
			| ShiftToken::PrimeSabacc => TokenKind::Fix,
			ShiftToken::Embargo
			| ShiftToken::Immunity
			| ShiftToken::Exhaustion
			| ShiftToken::DirectTransaction => TokenKind::Trick,
		}
	}

	/// Tokens that need another player (or yourself, for Exhaustion) chosen when played.
	pub fn requires_target(self) -> bool {
		matches!(
			self,
			ShiftToken::TargetTariff
			| ShiftToken::TargetAudit
			| ShiftToken::Exhaustion
			| ShiftToken::DirectTransaction
		)
	}

	pub fn target_may_be_self(self) -> bool {
		matches!(self, ShiftToken::Exhaustion)
	}

	/// Prime Sabacc rolls dice when it is played; every other token resolves immediately.
	pub fn rolls_on_play(self) -> bool {
		matches!(self, ShiftToken::PrimeSabacc)
	}
}
