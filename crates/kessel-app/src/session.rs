use std::collections::VecDeque;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use kessel_core::Action;
use kessel_core::ActionEvent;
use kessel_core::ActionEventKind;
use kessel_core::Card;
use kessel_core::Family;
use kessel_core::GameConfig;
use kessel_core::GameState;
use kessel_core::Phase;
use kessel_core::PlayerId;
use kessel_core::PlayerView;
use kessel_core::ShiftToken;
use kessel_core::ViewPhase;
use kessel_net::ClientEvent;
use kessel_net::ClientHandle;
use kessel_net::ClientStatus;
use kessel_net::HostEvent;
use kessel_net::HostHandle;
use kessel_proto::LobbyState;
use kessel_proto::SeatKind;

/// Reading pause placed before an opponent's action view is applied.
const PRESENTATION_PAUSE: Duration = Duration::from_millis(1000);
/// Minimum display time for your own action banner before a following turn banner.
const OWN_BANNER_HOLD: Duration = Duration::from_millis(800);

/// Seed for a fresh game: the host clock mixed a little so two quick games differ.
pub fn seed_from_clock() -> u64 {
	let nanos = (
		SystemTime::now()
		. duration_since(UNIX_EPOCH)
		. map(|duration| duration.as_nanos() as u64)
		. unwrap_or(0x5EED_0F_5ABACC)
	);
	nanos ^ (nanos.rotate_left(19)) ^ 0x9E37_79B9_7F4A_7C15
}

/// How a seat is displayed at the table (name + bot/connection status).
#[derive(Clone, Debug)]
pub struct SeatDisplay {
	pub name: String,
	pub is_bot: bool,
	pub connected: bool,
}

pub fn seats_from_lobby(lobby: &LobbyState) -> Vec<SeatDisplay> {
	lobby
	. seats
	. iter()
	. map(|seat| SeatDisplay {
		name: if seat.name.is_empty() { "Open seat".to_string() } else { seat.name.clone() },
		is_bot: seat.kind == SeatKind::Bot,
		connected: seat.connected || seat.kind == SeatKind::Bot,
	})
	. collect()
}

/// One banner-worthy announcement, rendered with the seat names of the table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BannerLine {
	Turn { actor: PlayerId },
	Stand { actor: PlayerId },
	Draw { actor: PlayerId, family: Family },
	PlayToken { actor: PlayerId, token: ShiftToken, target: Option<PlayerId> },
	ChooseDie { actor: PlayerId, value: u8, prime: bool, family: Option<Family> },
	Discard { actor: PlayerId, card: Card },
	NextRound { actor: PlayerId },
}

impl BannerLine {
	pub fn actor(&self) -> PlayerId {
		match self {
			BannerLine::Turn { actor }
			| BannerLine::Stand { actor }
			| BannerLine::Draw { actor, .. }
			| BannerLine::PlayToken { actor, .. }
			| BannerLine::ChooseDie { actor, .. }
			| BannerLine::Discard { actor, .. }
			| BannerLine::NextRound { actor } => *actor,
		}
	}
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerMessage {
	pub seq: u64,
	pub line: BannerLine,
}

enum PresentStep {
	Banner(BannerLine),
	Apply(PlayerView),
	Hold(Duration),
}

fn banner_for_action(event: ActionEvent) -> Option<BannerLine> {
	let actor = event.actor;
	match event.kind {
		ActionEventKind::PickTokens => None,
		ActionEventKind::PlayToken { token, target } => Some(BannerLine::PlayToken {
			actor,
			token,
			target,
		}),
		ActionEventKind::ChooseDie { value, prime, family } => {
			Some(BannerLine::ChooseDie { actor, value, prime, family })
		}
		ActionEventKind::Draw { family } => Some(BannerLine::Draw { actor, family }),
		ActionEventKind::Discard { card } => Some(BannerLine::Discard { actor, card }),
		ActionEventKind::Stand => Some(BannerLine::Stand { actor }),
		ActionEventKind::Continue => Some(BannerLine::NextRound { actor }),
	}
}

pub enum TableKind {
	Solo,
	Host(HostHandle),
	Client(ClientHandle),
}

/// One active game as seen by the local player.
pub struct TableSession {
	pub kind: TableKind,
	pub view: PlayerView,
	pub seats: Vec<SeatDisplay>,
	/// Connection / lifecycle banner (reconnecting, lost, ...). `None` while healthy.
	pub status: Option<String>,
	pub last_change: Instant,
	pub prev_phase: ViewPhase,
	pub reveal_started: Option<Instant>,
	pub notice: Option<(String, Instant)>,
	pub banner: Option<BannerMessage>,
	pub bot_delay: Duration,
	presentation: VecDeque<PresentStep>,
	presentation_wait: Option<Instant>,
	animation_until: Option<Instant>,
	awaiting_animations: bool,
	banner_shown_at: Option<Instant>,
	queued_action_seq: Option<u32>,
	queued_active: Option<PlayerId>,
	banner_seq: u64,
	solo_game: Option<GameState>,
	solo_pending: Option<(PlayerId, Instant)>,
}

fn solo_bot_actor(game: &GameState) -> Option<PlayerId> {
	let seat_count = game.players().len();
	match game.phase() {
		Phase::TokenPick => (
			(1..seat_count)
			. find(|index| !game.players()[*index].picked)
			. map(|index| index as PlayerId)
		),
		Phase::Turn | Phase::Discard { .. } | Phase::TokenRoll { .. } | Phase::Reveal { .. } => {
			game.active().filter(|actor| *actor != 0)
		}
		Phase::RoundEnd | Phase::GameOver => None,
	}
}

impl TableSession {
	pub fn solo(config: GameConfig, seed: u64, bot_delay_ms: u64) -> Option<TableSession> {
		let game = GameState::new(config, seed).ok()?;
		let view = game.view_for(0)?;
		let seats = (
			(0..usize::from(config.seats))
			. map(|index| SeatDisplay {
				name: if index == 0 { "You".to_string() } else { format!("Bot {}", index + 1) },
				is_bot: index != 0,
				connected: true,
			})
			. collect()
		);
		let now = Instant::now();
		let queued_action_seq = view.last_action.map(|event| event.seq);
		let queued_active = view.active;
		Some(TableSession {
			kind: TableKind::Solo,
			view,
			seats,
			status: None,
			last_change: now,
			prev_phase: ViewPhase::TokenPick,
			reveal_started: None,
			notice: None,
			banner: None,
			bot_delay: Duration::from_millis(bot_delay_ms),
			presentation: VecDeque::new(),
			presentation_wait: None,
			animation_until: None,
			awaiting_animations: false,
			banner_shown_at: None,
			queued_action_seq,
			queued_active,
			banner_seq: 0,
			solo_game: Some(game),
			solo_pending: None,
		})
	}

	pub fn host(view: PlayerView, seats: Vec<SeatDisplay>, handle: HostHandle) -> TableSession {
		let now = Instant::now();
		let prev_phase = view.phase.clone();
		let reveal_started = if is_revealed(&view.phase) { Some(now) } else { None };
		let queued_action_seq = view.last_action.map(|event| event.seq);
		let queued_active = view.active;
		TableSession {
			kind: TableKind::Host(handle),
			view,
			seats,
			status: None,
			last_change: now,
			prev_phase,
			reveal_started,
			notice: None,
			banner: None,
			bot_delay: Duration::from_millis(0),
			presentation: VecDeque::new(),
			presentation_wait: None,
			animation_until: None,
			awaiting_animations: false,
			banner_shown_at: None,
			queued_action_seq,
			queued_active,
			banner_seq: 0,
			solo_game: None,
			solo_pending: None,
		}
	}

	pub fn client(view: PlayerView, seats: Vec<SeatDisplay>, handle: ClientHandle) -> TableSession {
		let now = Instant::now();
		let prev_phase = view.phase.clone();
		let reveal_started = if is_revealed(&view.phase) { Some(now) } else { None };
		let queued_action_seq = view.last_action.map(|event| event.seq);
		let queued_active = view.active;
		TableSession {
			kind: TableKind::Client(handle),
			view,
			seats,
			status: None,
			last_change: now,
			prev_phase,
			reveal_started,
			notice: None,
			banner: None,
			bot_delay: Duration::from_millis(0),
			presentation: VecDeque::new(),
			presentation_wait: None,
			animation_until: None,
			awaiting_animations: false,
			banner_shown_at: None,
			queued_action_seq,
			queued_active,
			banner_seq: 0,
			solo_game: None,
			solo_pending: None,
		}
	}

	pub fn notify(&mut self, text: String) {
		self.notice = Some((text, Instant::now()));
	}

	pub fn is_connected(&self) -> bool {
		self.status.is_none()
	}

	/// Send an action from the local player. Always routed to the seat's owner.
	pub fn send(&mut self, action: Action) {
		match &mut self.kind {
			TableKind::Solo => {
				let Some(game) = self.solo_game.as_mut() else {
					return;
				};
				match game.apply(0, action) {
					Ok(()) => {
						self.solo_pending = None;
						self.refresh_solo_view();
					}
					Err(err) => self.notify(format!("Action rejected: {err}")),
				}
			}
			TableKind::Host(handle) => handle.send_action(action),
			TableKind::Client(handle) => handle.send_action(action),
		}
	}

	fn refresh_solo_view(&mut self) {
		if let Some(game) = self.solo_game.as_ref() {
			if let Some(view) = game.view_for(0) {
				self.queue_view(view);
			}
		}
	}

	fn queue_view(&mut self, view: PlayerView) {
		let you = view.you;
		let mut banner = None;
		if let Some(event) = view.last_action {
			if Some(event.seq) != self.queued_action_seq {
				self.queued_action_seq = Some(event.seq);
				banner = banner_for_action(event);
			}
		}
		let own_banner = banner.as_ref().map(|line| line.actor() == you).unwrap_or(false);
		if let Some(line) = banner {
			self.presentation.push_back(PresentStep::Banner(line));
		}
		let active = view.active;
		let turns = (
			matches!(view.phase, ViewPhase::Turn)
			&& active != self.queued_active
		);
		self.queued_active = active;
		self.presentation.push_back(PresentStep::Apply(view));
		if turns {
			if let Some(actor) = active {
				if own_banner {
					self.presentation.push_back(PresentStep::Hold(OWN_BANNER_HOLD));
				}
				self.presentation.push_back(PresentStep::Banner(BannerLine::Turn { actor }));
			}
		}
	}

	fn apply_view(&mut self, view: PlayerView, now: Instant) {
		let revealing = is_revealed(&view.phase);
		let was_revealing = is_revealed(&self.prev_phase);
		if revealing && !was_revealing {
			self.reveal_started = Some(now);
		}
		if !revealing {
			self.reveal_started = None;
		}
		self.prev_phase = view.phase.clone();
		self.view = view;
		self.last_change = now;
	}

	/// The table reports when the animations for the last applied view will end.
	pub fn report_animations(&mut self, until: Option<Instant>) {
		self.awaiting_animations = false;
		self.animation_until = until;
	}

	fn advance_presentation(&mut self, now: Instant) {
		if self.awaiting_animations {
			return;
		}
		if let Some(until) = self.animation_until {
			if now < until {
				return;
			}
			self.animation_until = None;
		}
		if let Some(until) = self.presentation_wait {
			if now < until {
				return;
			}
			self.presentation_wait = None;
		}
		while let Some(step) = self.presentation.pop_front() {
			match step {
				PresentStep::Banner(line) => {
					let pause = line.actor() != self.view.you;
					self.banner_seq = self.banner_seq.wrapping_add(1);
					self.banner = Some(BannerMessage { seq: self.banner_seq, line });
					self.banner_shown_at = Some(now);
					if pause {
						self.presentation_wait = Some(now + PRESENTATION_PAUSE);
						return;
					}
				}
				PresentStep::Apply(view) => {
					self.apply_view(view, now);
					self.awaiting_animations = true;
					self.animation_until = None;
					return;
				}
				PresentStep::Hold(duration) => {
					let until = (
						self
						. banner_shown_at
						. map(|shown| shown + duration)
						. unwrap_or(now + duration)
					);
					if until > now {
						self.presentation_wait = Some(until);
						return;
					}
				}
			}
		}
	}

	fn notify_local(&mut self, text: String) {
		self.notice = Some((text, Instant::now()));
	}

	/// Drain networking events (or advance bots in solo). Call once per frame.
	pub fn poll(&mut self) {
		let mut host_events = Vec::new();
		let mut client_events = Vec::new();
		match &mut self.kind {
			TableKind::Solo => {}
			TableKind::Host(handle) => {
				while let Ok(event) = handle.events.try_recv() {
					host_events.push(event);
				}
			}
			TableKind::Client(handle) => {
				while let Ok(event) = handle.events.try_recv() {
					client_events.push(event);
				}
			}
		}
		for event in host_events {
			match event {
				HostEvent::View(view) => self.queue_view(view),
				HostEvent::SeatUpdate { seat, name, is_bot, connected } => {
					if let Some(slot) = self.seats.get_mut(usize::from(seat)) {
						*slot = SeatDisplay { name, is_bot, connected };
					}
				}
				HostEvent::Notice(text) => self.notify_local(text),
				HostEvent::Error(text) => {
					self.status = Some(text.clone());
					self.notify_local(text);
				}
				HostEvent::Lobby(_) | HostEvent::JoinRequest { .. } => {}
			}
		}
		for event in client_events {
			match event {
				ClientEvent::View(view) => self.queue_view(view),
				ClientEvent::SeatUpdate { seat, name, is_bot, connected } => {
					if let Some(slot) = self.seats.get_mut(usize::from(seat)) {
						*slot = SeatDisplay { name, is_bot, connected };
					}
				}
				ClientEvent::Notice(text) => self.notify_local(text),
				ClientEvent::Status(status) => {
					self.status = match status {
						ClientStatus::Online { .. } => None,
						ClientStatus::Connecting => Some("Connecting...".to_string()),
						ClientStatus::Reconnecting { attempt } => {
							Some(format!("Connection lost - reconnecting (attempt {attempt})..."))
						}
					};
				}
				ClientEvent::Lost(reason) => {
					self.status = Some(format!("{reason} Return to the main menu to start a new game."));
				}
				ClientEvent::Rejected(reason) => {
					self.status = Some(reason);
				}
				ClientEvent::Lobby(_) => {}
			}
		}
		if matches!(self.kind, TableKind::Solo) {
			self.pump_solo();
		}
		self.advance_presentation(Instant::now());
	}

	fn pump_solo(&mut self) {
		let Some(game) = self.solo_game.as_ref() else {
			return;
		};
		if matches!(game.phase(), Phase::GameOver) {
			return;
		}
		let Some(actor) = solo_bot_actor(game) else {
			self.solo_pending = None;
			return;
		};
		let now = Instant::now();
		match self.solo_pending {
			Some((pending_actor, due)) if pending_actor == actor && now >= due => {
				let Some(view) = game.view_for(actor) else {
					return;
				};
				let Some(action) = kessel_bot::choose_action(&view) else {
					self.solo_pending = None;
					return;
				};
				let result = match self.solo_game.as_mut() {
					Some(game) => game.apply(actor, action),
					None => return,
				};
				self.solo_pending = None;
				if let Err(err) = result {
					self.notify_local(format!("Bot action failed: {err}"));
				}
				self.refresh_solo_view();
			}
			Some((pending_actor, _)) if pending_actor == actor => {}
			_ => {
				self.solo_pending = Some((actor, now + self.bot_delay));
			}
		}
	}
}

fn is_revealed(phase: &ViewPhase) -> bool {
	matches!(phase, ViewPhase::Reveal | ViewPhase::RoundEnd | ViewPhase::GameOver)
}

#[cfg(test)]
mod tests {
	use kessel_core::DiscardPick;
	use kessel_core::PileKind;
	use kessel_core::PileSource;

	use super::*;

	#[test]
	fn presentation_pauses_opponents_but_not_local_actions() {
		let mut session = TableSession::solo(GameConfig::default(), 4321, 60_000).expect("solo");
		let picks = [
			[ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::TargetTariff],
			[ShiftToken::ExtraRefund, ShiftToken::GeneralTariff, ShiftToken::Embargo],
		];
		let now = Instant::now();
		{
			let game = session.solo_game.as_mut().expect("solo game");
			game.apply(0, Action::PickTokens { tokens: picks[0] }).expect("pick 0");
			game.apply(1, Action::PickTokens { tokens: picks[1] }).expect("pick 1");
		}
		let view = session.solo_game.as_ref().expect("game").view_for(0).expect("view");
		session.queue_view(view);
		session.advance_presentation(now);
		assert!(session.awaiting_animations, "the applied view waits for its animation report");
		session.report_animations(None);
		session.advance_presentation(now);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Turn { actor: 0 }),
		);
		assert!(session.presentation_wait.is_none(), "your turn banner does not pause");
		let game = session.solo_game.as_mut().expect("game");
		let source = PileSource { family: Family::Blood, kind: PileKind::Draw };
		game.apply(0, Action::Draw { source }).expect("draw");
		let drawn = match game.phase() {
			Phase::Discard { drawn, .. } => *drawn,
			_ => panic!("expected discard phase"),
		};
		let view = game.view_for(0).expect("view");
		session.queue_view(view);
		session.advance_presentation(now);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Draw { actor: 0, family: Family::Blood }),
		);
		assert!(session.presentation_wait.is_none(), "own draw has no pause");
		assert!(matches!(session.view.phase, ViewPhase::Discard { family: Family::Blood, .. }));
		assert!(session.awaiting_animations);
		let draw_done = now + Duration::from_millis(480);
		session.report_animations(Some(draw_done));
		session.advance_presentation(now);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Draw { actor: 0, family: Family::Blood }),
			"banner stays on the draw while the draw animation runs",
		);
		let game = session.solo_game.as_mut().expect("game");
		game.apply(0, Action::Discard { pick: DiscardPick::Drawn }).expect("discard");
		let view = game.view_for(0).expect("view");
		session.queue_view(view);
		session.advance_presentation(draw_done);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Discard { actor: 0, card: drawn }),
		);
		assert_eq!(session.view.active, Some(1), "own view applies without pause");
		assert!(session.awaiting_animations);
		let discard_done = draw_done + Duration::from_millis(1200);
		session.report_animations(Some(discard_done));
		let hold_expired = draw_done + OWN_BANNER_HOLD + Duration::from_millis(100);
		session.advance_presentation(hold_expired);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Discard { actor: 0, card: drawn }),
			"banner stays on the discard until its animation finishes",
		);
		session.advance_presentation(discard_done);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Turn { actor: 1 }),
		);
		assert_eq!(session.presentation_wait, Some(discard_done + PRESENTATION_PAUSE));
		let game = session.solo_game.as_mut().expect("game");
		game.apply(1, Action::Stand).expect("stand");
		let view = game.view_for(0).expect("view");
		session.queue_view(view);
		let action_shown = discard_done + PRESENTATION_PAUSE;
		session.advance_presentation(action_shown);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Stand { actor: 1 }),
		);
		assert_eq!(session.view.active, Some(1), "opponent action waits for its pause");
		assert_eq!(session.presentation_wait, Some(action_shown + PRESENTATION_PAUSE));
		let applied = action_shown + PRESENTATION_PAUSE;
		session.advance_presentation(applied);
		assert_eq!(session.view.active, Some(0), "opponent view applied after pause");
		assert!(session.awaiting_animations);
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Stand { actor: 1 }),
			"turn banner waits for the animation report",
		);
		session.advance_presentation(applied + Duration::from_secs(5));
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Stand { actor: 1 }),
			"no next step runs before the table reports animations",
		);
		session.report_animations(None);
		session.advance_presentation(applied + Duration::from_secs(5));
		assert_eq!(
			session.banner.as_ref().map(|banner| &banner.line),
			Some(&BannerLine::Turn { actor: 0 }),
		);
		assert!(session.presentation_wait.is_none(), "your turn does not pause");
	}
}
