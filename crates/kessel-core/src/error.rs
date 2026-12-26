use std::fmt;

/// Reason an action was rejected. A rejected action never changes game state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RuleError {
	InvalidConfig(&'static str),
	NotAPlayer,
	WrongPhase(&'static str),
	NotYourTurn,
	HostOnly,
	AlreadyPicked,
	InvalidTokenPick,
	TokenNotOwned,
	TokenAlreadyPlayedThisTurn,
	InvalidTarget,
	MustStand,
	NotEnoughChips,
	PileEmpty,
	BadDieIndex,
}

impl fmt::Display for RuleError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			RuleError::InvalidConfig(reason) => write!(f, "invalid game configuration: {reason}"),
			RuleError::NotAPlayer => write!(f, "not a seat at this table"),
			RuleError::WrongPhase(reason) => write!(f, "action not allowed now: {reason}"),
			RuleError::NotYourTurn => write!(f, "it is not your decision to make"),
			RuleError::HostOnly => write!(f, "only the host can do that"),
			RuleError::AlreadyPicked => write!(f, "tokens were already picked"),
			RuleError::InvalidTokenPick => write!(f, "pick exactly 3 different shift tokens"),
			RuleError::TokenNotOwned => write!(f, "you do not hold that shift token"),
			RuleError::TokenAlreadyPlayedThisTurn => write!(f, "a shift token was already played this turn"),
			RuleError::InvalidTarget => write!(f, "that target is not valid for this token"),
			RuleError::MustStand => write!(f, "an Embargo forces you to stand this turn"),
			RuleError::NotEnoughChips => write!(f, "you need a chip to draw"),
			RuleError::PileEmpty => write!(f, "that pile is empty"),
			RuleError::BadDieIndex => write!(f, "pick one of the two dice"),
		}
	}
}

impl std::error::Error for RuleError {}
