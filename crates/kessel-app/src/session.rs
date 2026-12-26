use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use kessel_core::Action;
use kessel_core::GameConfig;
use kessel_core::GameState;
use kessel_core::Phase;
use kessel_core::PlayerId;
use kessel_core::PlayerView;
use kessel_core::ViewPhase;
use kessel_net::ClientEvent;
use kessel_net::ClientHandle;
use kessel_net::ClientStatus;
use kessel_net::HostEvent;
use kessel_net::HostHandle;
use kessel_proto::LobbyState;
use kessel_proto::SeatKind;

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
	pub bot_delay: Duration,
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
		Some(TableSession {
			kind: TableKind::Solo,
			view,
			seats,
			status: None,
			last_change: now,
			prev_phase: ViewPhase::TokenPick,
			reveal_started: None,
			notice: None,
			bot_delay: Duration::from_millis(bot_delay_ms),
			solo_game: Some(game),
			solo_pending: None,
		})
	}

	pub fn host(view: PlayerView, seats: Vec<SeatDisplay>, handle: HostHandle) -> TableSession {
		let now = Instant::now();
		let prev_phase = view.phase.clone();
		let reveal_started = if is_revealed(&view.phase) { Some(now) } else { None };
		TableSession {
			kind: TableKind::Host(handle),
			view,
			seats,
			status: None,
			last_change: now,
			prev_phase,
			reveal_started,
			notice: None,
			bot_delay: Duration::from_millis(0),
			solo_game: None,
			solo_pending: None,
		}
	}

	pub fn client(view: PlayerView, seats: Vec<SeatDisplay>, handle: ClientHandle) -> TableSession {
		let now = Instant::now();
		let prev_phase = view.phase.clone();
		let reveal_started = if is_revealed(&view.phase) { Some(now) } else { None };
		TableSession {
			kind: TableKind::Client(handle),
			view,
			seats,
			status: None,
			last_change: now,
			prev_phase,
			reveal_started,
			notice: None,
			bot_delay: Duration::from_millis(0),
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
				self.set_view(view);
			}
		}
	}

	pub fn set_view(&mut self, view: PlayerView) {
		let now = Instant::now();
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
				HostEvent::View(view) => self.set_view(view),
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
				ClientEvent::View(view) => self.set_view(view),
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
