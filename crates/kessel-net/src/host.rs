use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use iroh::Endpoint;
use iroh::EndpointId;
use iroh::SecretKey;
use iroh::endpoint::Connection;
use iroh::endpoint::presets;
use kessel_core::Action;
use kessel_core::GameConfig;
use kessel_core::GameState;
use kessel_core::Phase;
use kessel_core::PlayerView;
use kessel_proto::ALPN;
use kessel_proto::ClientMsg;
use kessel_proto::HostMsg;
use kessel_proto::LobbyState;
use kessel_proto::PROTOCOL_VERSION;
use kessel_proto::SeatInfo;
use kessel_proto::SeatKind;
use tokio::sync::mpsc;
use tokio::sync::oneshot;

use crate::invite::encode_invite;
use crate::wire::read_frame;
use crate::wire::write_frame;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SeatChoice {
	Bot,
	Open,
}

#[derive(Clone, Debug)]
pub struct HostSettings {
	pub seats: u8,
	pub starting_chips: u8,
	pub early_reveal_on_all_stand: bool,
	pub buy_in_credits: u32,
	/// Artificial pause before each bot action so humans can follow the table.
	pub bot_delay_ms: u64,
}

impl HostSettings {
	pub fn solo(seats: u8) -> HostSettings {
		HostSettings {
			seats,
			starting_chips: 6,
			early_reveal_on_all_stand: false,
			buy_in_credits: 100,
			bot_delay_ms: 650,
		}
	}
}

#[derive(Clone, Debug)]
pub enum HostCommand {
	SetSeatChoice { seat: u8, choice: SeatChoice },
	SetConfig { starting_chips: u8, early_reveal_on_all_stand: bool },
	StartGame { seed: u64 },
	ApproveJoin { request_id: u64, seat: u8 },
	RejectJoin { request_id: u64, reason: String },
	ReplaceWithBot { seat: u8 },
	Action { action: Action },
	Shutdown,
}

#[derive(Clone, Debug)]
pub enum HostEvent {
	Lobby(LobbyState),
	JoinRequest { request_id: u64, name: String, node: String },
	/// The host player's own redacted view (seat 0).
	View(PlayerView),
	SeatUpdate { seat: u8, name: String, is_bot: bool, connected: bool },
	Notice(String),
	Error(String),
}

/// UI-side handle to a running host task.
pub struct HostHandle {
	pub(crate) commands: mpsc::UnboundedSender<HostCommand>,
	pub events: mpsc::UnboundedReceiver<HostEvent>,
}

impl HostHandle {
	pub fn set_seat_choice(&self, seat: u8, choice: SeatChoice) {
		let _ = self.commands.send(HostCommand::SetSeatChoice { seat, choice });
	}

	pub fn set_config(&self, starting_chips: u8, early_reveal_on_all_stand: bool) {
		let _ = self.commands.send(HostCommand::SetConfig { starting_chips, early_reveal_on_all_stand });
	}

	pub fn start_game(&self, seed: u64) {
		let _ = self.commands.send(HostCommand::StartGame { seed });
	}

	pub fn approve_join(&self, request_id: u64, seat: u8) {
		let _ = self.commands.send(HostCommand::ApproveJoin { request_id, seat });
	}

	pub fn reject_join(&self, request_id: u64) {
		let _ = self.commands.send(HostCommand::RejectJoin {
			request_id,
			reason: "The host declined the join request.".to_string(),
		});
	}

	pub fn replace_with_bot(&self, seat: u8) {
		let _ = self.commands.send(HostCommand::ReplaceWithBot { seat });
	}

	pub fn send_action(&self, action: Action) {
		let _ = self.commands.send(HostCommand::Action { action });
	}

	pub fn shutdown(&self) {
		let _ = self.commands.send(HostCommand::Shutdown);
	}

	pub fn try_event(&mut self) -> Option<HostEvent> {
		self.events.try_recv().ok()
	}
}

/// Spawn a host on the global iroh network (relays and discovery enabled).
pub fn spawn_host(
	runtime: &tokio::runtime::Handle,
	identity: SecretKey,
	host_name: String,
	settings: HostSettings,
) -> HostHandle {
	let (command_tx, command_rx) = mpsc::unbounded_channel();
	let (event_tx, event_rx) = mpsc::unbounded_channel();
	runtime.spawn(async move {
		let builder = (
			Endpoint::builder(presets::N0)
			. secret_key(identity)
			. alpns(vec![ALPN.to_vec()])
		);
		match builder.bind().await {
			Ok(endpoint) => {
				// Wait briefly for the relay so the invite carries a reachable relay URL.
				let _ = tokio::time::timeout(Duration::from_secs(8), endpoint.online()).await;
				let result = run_host(endpoint, host_name, settings, event_tx.clone(), command_rx).await;
				if let Err(err) = result {
					let _ = event_tx.send(HostEvent::Error(format!("Host stopped: {err:#}")));
				}
			}
			Err(err) => {
				let _ = event_tx.send(HostEvent::Error(format!("Could not start networking: {err}")));
			}
		}
	});
	HostHandle { commands: command_tx, events: event_rx }
}

struct Seat {
	kind: SeatKind,
	name: String,
	node: Option<EndpointId>,
	connected: bool,
}

impl Seat {
	fn info(&self) -> SeatInfo {
		SeatInfo { kind: self.kind, name: self.name.clone(), connected: self.connected }
	}
}

struct ConnectionSlot {
	conn_id: u64,
	out_tx: mpsc::UnboundedSender<HostMsg>,
}

struct PendingJoin {
	name: String,
	node: EndpointId,
	reply: oneshot::Sender<HelloReply>,
}

enum HelloReply {
	Accept {
		seat: u8,
		conn_id: u64,
		welcome: HostMsg,
		initial: Vec<HostMsg>,
		out_rx: mpsc::UnboundedReceiver<HostMsg>,
	},
	Reject {
		reason: String,
	},
}

enum ConnEvent {
	Hello {
		node: EndpointId,
		name: String,
		version: u16,
		reply: oneshot::Sender<HelloReply>,
	},
	Action {
		conn_id: u64,
		seat: u8,
		action: Action,
	},
	Disconnected {
		conn_id: u64,
		seat: u8,
	},
}

fn sanitize_name(raw: &str) -> String {
	let cleaned: String = raw.chars().filter(|ch| !ch.is_control()).collect();
	let shortened: String = cleaned.trim().chars().take(20).collect();
	if shortened.is_empty() {
		"Player".to_string()
	} else {
		shortened
	}
}

fn bot_actor(game: &GameState, seats: &[Seat]) -> Option<u8> {
	match game.phase() {
		Phase::TokenPick => (
			(1..seats.len())
			. find(|index| seats[*index].kind == SeatKind::Bot && !game.players()[*index].picked)
			. map(|index| index as u8)
		),
		Phase::Turn | Phase::Discard { .. } | Phase::TokenRoll { .. } | Phase::Reveal { .. } => {
			game.active().filter(|actor| {
				let index = usize::from(*actor);
				index < seats.len() && seats[index].kind == SeatKind::Bot
			})
		}
		Phase::RoundEnd | Phase::GameOver => None,
	}
}

/// Runs the authoritative host until shutdown or endpoint closure.
pub async fn run_host(
	endpoint: Endpoint,
	host_name: String,
	settings: HostSettings,
	events: mpsc::UnboundedSender<HostEvent>,
	mut commands: mpsc::UnboundedReceiver<HostCommand>,
) -> Result<()> {
	let invite = encode_invite(&endpoint.addr());
	let (conn_tx, mut conn_rx) = mpsc::unbounded_channel::<ConnEvent>();
	let mut state = HostState::new(host_name, settings, invite, events, conn_tx.clone());
	state.emit_lobby();

	loop {
		tokio::select! {
			incoming = endpoint.accept() => {
				let Some(incoming) = incoming else {
					break;
				};
				let conn_tx = conn_tx.clone();
				tokio::spawn(async move {
					if let Ok(connection) = incoming.await {
						handle_conn(connection, conn_tx).await;
					}
				});
			}
			command = commands.recv() => {
				match command {
					Some(HostCommand::Shutdown) | None => break,
					Some(command) => state.handle_command(command),
				}
			}
			event = conn_rx.recv() => {
				if let Some(event) = event {
					state.handle_conn_event(event);
				}
			}
		}
		state.drive_bots().await;
	}
	endpoint.close().await;
	Ok(())
}

struct HostState {
	seats: Vec<Seat>,
	config: GameConfig,
	host_name: String,
	invite: String,
	started: bool,
	game: Option<GameState>,
	connections: Vec<Option<ConnectionSlot>>,
	pending: HashMap<u64, PendingJoin>,
	next_request: u64,
	next_conn: u64,
	bot_delay_ms: u64,
	events: mpsc::UnboundedSender<HostEvent>,
}

impl HostState {
	fn new(
		host_name: String,
		settings: HostSettings,
		invite: String,
		events: mpsc::UnboundedSender<HostEvent>,
		_conn_tx: mpsc::UnboundedSender<ConnEvent>,
	) -> HostState {
		let count = usize::from(settings.seats);
		let mut seats = Vec::with_capacity(count);
		for index in 0..count {
			if index == 0 {
				seats.push(Seat {
					kind: SeatKind::Human,
					name: host_name.clone(),
					node: None,
					connected: true,
				});
			} else {
				seats.push(Seat {
					kind: SeatKind::Bot,
					name: format!("Bot {}", index + 1),
					node: None,
					connected: false,
				});
			}
		}
		let config = GameConfig {
			seats: settings.seats,
			starting_chips: settings.starting_chips,
			early_reveal_on_all_stand: settings.early_reveal_on_all_stand,
			buy_in_credits: settings.buy_in_credits,
		};
		HostState {
			seats,
			config,
			host_name,
			invite,
			started: false,
			game: None,
			connections: (0..count).map(|_| None).collect(),
			pending: HashMap::new(),
			next_request: 1,
			next_conn: 1,
			bot_delay_ms: settings.bot_delay_ms,
			events,
		}
	}

	fn lobby(&self) -> LobbyState {
		LobbyState {
			host_name: self.host_name.clone(),
			invite: self.invite.clone(),
			config: self.config,
			seats: self.seats.iter().map(Seat::info).collect(),
			started: self.started,
		}
	}

	fn emit_lobby(&self) {
		let _ = self.events.send(HostEvent::Lobby(self.lobby()));
	}

	fn broadcast_lobby(&self) {
		let lobby = self.lobby();
		for (index, slot) in self.connections.iter().enumerate() {
			if index == 0 {
				continue;
			}
			if let Some(slot) = slot {
				let _ = slot.out_tx.send(HostMsg::Lobby(lobby.clone()));
			}
		}
		self.emit_lobby();
	}

	fn send_view(&self, seat: usize, view: &PlayerView) {
		if seat == 0 {
			let _ = self.events.send(HostEvent::View(view.clone()));
		} else if let Some(Some(slot)) = self.connections.get(seat) {
			let _ = slot.out_tx.send(HostMsg::View(Box::new(view.clone())));
		}
	}

	fn try_view(&self, seat: u8) -> Option<PlayerView> {
		self.game.as_ref().and_then(|game| game.view_for(seat))
	}

	fn broadcast_views(&self) {
		let Some(game) = &self.game else {
			return;
		};
		for (index, seat) in self.seats.iter().enumerate() {
			if seat.kind != SeatKind::Human {
				continue;
			}
			if index > 0 && self.connections[index].is_none() {
				continue;
			}
			if let Some(view) = game.view_for(index as u8) {
				self.send_view(index, &view);
			}
		}
	}

	fn seat_update(&self, seat: usize) {
		let current = &self.seats[seat];
		let is_bot = current.kind == SeatKind::Bot;
		let connected = is_bot || current.connected;
		let _ = self.events.send(HostEvent::SeatUpdate {
			seat: seat as u8,
			name: current.name.clone(),
			is_bot,
			connected,
		});
		let message = HostMsg::SeatUpdate {
			seat: seat as u8,
			name: current.name.clone(),
			is_bot,
			connected,
		};
		for (index, slot) in self.connections.iter().enumerate() {
			if index == 0 {
				continue;
			}
			if let Some(slot) = slot {
				let _ = slot.out_tx.send(message.clone());
			}
		}
	}

	fn handle_conn_event(&mut self, event: ConnEvent) {
		match event {
			ConnEvent::Hello { node, name, version, reply } => {
				self.handle_hello(node, name, version, reply);
			}
			ConnEvent::Action { conn_id, seat, action } => {
				let index = usize::from(seat);
				let current = (
					self.connections.get(index).and_then(|slot| slot.as_ref()).map(|slot| slot.conn_id)
				);
				if current == Some(conn_id) {
					self.apply_action(seat, action);
				}
			}
			ConnEvent::Disconnected { conn_id, seat } => {
				let index = usize::from(seat);
				let current = (
					self.connections.get(index).and_then(|slot| slot.as_ref()).map(|slot| slot.conn_id)
				);
				if current != Some(conn_id) {
					return;
				}
				self.connections[index] = None;
				self.seats[index].connected = false;
				if self.started {
					self.seat_update(index);
				} else {
					self.broadcast_lobby();
				}
			}
		}
	}

	fn handle_hello(
		&mut self,
		node: EndpointId,
		name: String,
		version: u16,
		reply: oneshot::Sender<HelloReply>,
	) {
		if version != PROTOCOL_VERSION {
			let _ = reply.send(HelloReply::Reject {
				reason: "Protocol version mismatch. Both sides need the same game version.".to_string(),
			});
			return;
		}
		let display_name = sanitize_name(&name);
		let existing = (
			self
			. seats
			. iter()
			. position(|seat| seat.kind == SeatKind::Human && seat.node == Some(node))
		);
		if let Some(seat) = existing {
			self.accept_connection(seat, node, display_name, reply);
			return;
		}
		if self.started {
			let _ = reply.send(HelloReply::Reject {
				reason: "This game is already in progress.".to_string(),
			});
			return;
		}
		if !self.seats.iter().any(|seat| seat.kind == SeatKind::Open) {
			let _ = reply.send(HelloReply::Reject {
				reason: "This table is full.".to_string(),
			});
			return;
		}
		let request_id = self.next_request;
		self.next_request += 1;
		self.pending.insert(request_id, PendingJoin { name: display_name.clone(), node, reply });
		let _ = self.events.send(HostEvent::JoinRequest {
			request_id,
			name: display_name,
			node: node.fmt_short().to_string(),
		});
	}

	fn accept_connection(
		&mut self,
		seat: usize,
		node: EndpointId,
		name: String,
		reply: oneshot::Sender<HelloReply>,
	) {
		let conn_id = self.next_conn;
		self.next_conn += 1;
		let (out_tx, out_rx) = mpsc::unbounded_channel();
		self.connections[seat] = Some(ConnectionSlot { conn_id, out_tx: out_tx.clone() });
		{
			let target = &mut self.seats[seat];
			target.kind = SeatKind::Human;
			target.name = name;
			target.node = Some(node);
			target.connected = true;
		}
		let welcome = HostMsg::Welcome {
			protocol_version: PROTOCOL_VERSION,
			seat: seat as u8,
			host_name: self.host_name.clone(),
		};
		let initial = if self.started {
			// Reconnect (or first join) into a running game: refresh the lobby snapshot, then the view.
			let mut messages = vec![HostMsg::Lobby(self.lobby())];
			if let Some(view) = self.try_view(seat as u8) {
				messages.push(HostMsg::View(Box::new(view)));
			}
			messages
		} else {
			vec![HostMsg::Lobby(self.lobby())]
		};
		let accepted = reply.send(HelloReply::Accept { seat: seat as u8, conn_id, welcome, initial, out_rx });
		if accepted.is_err() {
			// Client vanished before the decision arrived; free the seat again.
			if !self.started {
				self.connections[seat] = None;
				let target = &mut self.seats[seat];
				target.kind = SeatKind::Open;
				target.name.clear();
				target.node = None;
				target.connected = false;
				self.broadcast_lobby();
			}
			return;
		}
		if self.started {
			self.seat_update(seat);
			self.broadcast_views();
		} else {
			self.broadcast_lobby();
			self.seat_update(seat);
		}
	}

	fn apply_action(&mut self, actor: u8, action: Action) {
		if !self.started {
			return;
		}
		let result = match self.game.as_mut() {
			Some(game) => game.apply(actor, action),
			None => return,
		};
		match result {
			Ok(()) => self.broadcast_views(),
			Err(err) => {
				let text = format!("Action rejected: {err}");
				if actor == 0 {
					let _ = self.events.send(HostEvent::Notice(text.clone()));
				}
				let index = usize::from(actor);
				if let Some(Some(slot)) = self.connections.get(index) {
					let _ = slot.out_tx.send(HostMsg::Notice { text });
				}
				if let Some(view) = self.try_view(actor) {
					self.send_view(index, &view);
				}
			}
		}
	}

	fn handle_command(&mut self, command: HostCommand) {
		match command {
			HostCommand::SetSeatChoice { seat, choice } => self.set_seat_choice(seat, choice),
			HostCommand::SetConfig { starting_chips, early_reveal_on_all_stand } => {
				if self.started {
					return;
				}
				let config = GameConfig { starting_chips, early_reveal_on_all_stand, ..self.config };
				if config.validate().is_err() {
					let _ = (
						self
						. events
						. send(HostEvent::Notice("Starting chips must be between 4 and 8.".to_string()))
					);
					return;
				}
				self.config = config;
				self.broadcast_lobby();
			}
			HostCommand::StartGame { seed } => self.start_game(seed),
			HostCommand::ApproveJoin { request_id, seat } => self.approve_join(request_id, seat),
			HostCommand::RejectJoin { request_id, reason } => {
				if let Some(pending) = self.pending.remove(&request_id) {
					let _ = pending.reply.send(HelloReply::Reject { reason });
				}
			}
			HostCommand::ReplaceWithBot { seat } => self.replace_with_bot(seat),
			HostCommand::Action { action } => self.apply_action(0, action),
			HostCommand::Shutdown => {}
		}
	}

	fn set_seat_choice(&mut self, seat: u8, choice: SeatChoice) {
		let index = usize::from(seat);
		if self.started || index == 0 || index >= self.seats.len() {
			return;
		}
		self.connections[index] = None;
		let target = &mut self.seats[index];
		target.node = None;
		match choice {
			SeatChoice::Bot => {
				target.kind = SeatKind::Bot;
				target.name = format!("Bot {}", index + 1);
				target.connected = false;
			}
			SeatChoice::Open => {
				target.kind = SeatKind::Open;
				target.name.clear();
				target.connected = false;
			}
		}
		self.broadcast_lobby();
	}

	fn start_game(&mut self, seed: u64) {
		if self.started {
			return;
		}
		let ready = self.seats.iter().enumerate().skip(1).all(|(index, seat)| match seat.kind {
			SeatKind::Bot => true,
			SeatKind::Human => seat.connected && self.connections[index].is_some(),
			SeatKind::Open => false,
		});
		if !ready {
			let _ = self.events.send(HostEvent::Notice(
				"Every seat must be filled by a connected player or a bot before starting.".to_string(),
			));
			return;
		}
		match GameState::new(self.config, seed) {
			Ok(game) => {
				self.started = true;
				self.game = Some(game);
				self.broadcast_lobby();
				self.broadcast_views();
			}
			Err(err) => {
				let _ = self.events.send(HostEvent::Notice(format!("Could not start: {err}")));
			}
		}
	}

	fn approve_join(&mut self, request_id: u64, seat: u8) {
		if !self.pending.contains_key(&request_id) {
			return;
		}
		let index = usize::from(seat);
		let seat_ok = (
			!self.started
			&& index > 0
			&& index < self.seats.len()
			&& self.seats[index].kind == SeatKind::Open
		);
		if !seat_ok {
			let _ = self.events.send(HostEvent::Notice("That seat is no longer open.".to_string()));
			return;
		}
		let Some(pending) = self.pending.remove(&request_id) else {
			return;
		};
		self.accept_connection(index, pending.node, pending.name, pending.reply);
	}

	fn replace_with_bot(&mut self, seat: u8) {
		let index = usize::from(seat);
		if (
			!self.started
			|| index == 0
			|| index >= self.seats.len()
			|| self.seats[index].kind != SeatKind::Human
		) {
			return;
		}
		self.connections[index] = None;
		let target = &mut self.seats[index];
		target.kind = SeatKind::Bot;
		target.name = format!("Bot {}", index + 1);
		target.node = None;
		target.connected = false;
		self.seat_update(index);
	}

	async fn drive_bots(&mut self) {
		loop {
			let Some(actor) = self.game.as_ref().and_then(|game| bot_actor(game, &self.seats)) else {
				break;
			};
			if self.bot_delay_ms > 0 {
				tokio::time::sleep(Duration::from_millis(self.bot_delay_ms)).await;
			}
			let Some(view) = self.try_view(actor) else {
				break;
			};
			let Some(action) = kessel_bot::choose_action(&view) else {
				break;
			};
			let result = match self.game.as_mut() {
				Some(game) => game.apply(actor, action),
				None => break,
			};
			if result.is_err() {
				break;
			}
			self.broadcast_views();
		}
	}
}

async fn finish_rejection(mut send: iroh::endpoint::SendStream, connection: Connection, reason: String) {
	let _ = write_frame(&mut send, &HostMsg::Rejected { reason }).await;
	let _ = send.finish();
	// Keep the connection alive until the peer has read the rejection and closed its side.
	let _ = tokio::time::timeout(Duration::from_secs(3), connection.closed()).await;
}

async fn handle_conn(connection: Connection, events: mpsc::UnboundedSender<ConnEvent>) {
	let Ok((mut send, mut recv)) = connection.accept_bi().await else {
		return;
	};
	let hello = match read_frame::<ClientMsg, _>(&mut recv).await {
		Ok(ClientMsg::Hello { protocol_version, name }) => (protocol_version, name),
		_ => {
			finish_rejection(send, connection, "Expected a hello message.".to_string()).await;
			return;
		}
	};
	let node = connection.remote_id();
	let (reply_tx, reply_rx) = oneshot::channel();
	let hello_event = ConnEvent::Hello {
		node,
		name: hello.1,
		version: hello.0,
		reply: reply_tx,
	};
	if events.send(hello_event).is_err() {
		return;
	}
	let Ok(reply) = reply_rx.await else {
		return;
	};
	let (seat, conn_id, mut out_rx) = match reply {
		HelloReply::Reject { reason } => {
			finish_rejection(send, connection, reason).await;
			return;
		}
		HelloReply::Accept { seat, conn_id, welcome, initial, out_rx } => {
			if write_frame(&mut send, &welcome).await.is_err() {
				let _ = events.send(ConnEvent::Disconnected { conn_id, seat });
				return;
			}
			let mut all_sent = true;
			for message in &initial {
				if write_frame(&mut send, message).await.is_err() {
					all_sent = false;
					break;
				}
			}
			if !all_sent {
				let _ = events.send(ConnEvent::Disconnected { conn_id, seat });
				return;
			}
			(seat, conn_id, out_rx)
		}
	};
	loop {
		tokio::select! {
			outgoing = out_rx.recv() => {
				match outgoing {
					Some(message) => {
						if write_frame(&mut send, &message).await.is_err() {
							break;
						}
					}
					None => {
						// The host dropped this connection (replaced or shutting down).
						let _ = send.finish();
						let _ = connection.close(0u32.into(), b"replaced");
						let _ = events.send(ConnEvent::Disconnected { conn_id, seat });
						return;
					}
				}
			}
			incoming = read_frame::<ClientMsg, _>(&mut recv) => {
				match incoming {
					Ok(ClientMsg::Action { action }) => {
						let _ = events.send(ConnEvent::Action { conn_id, seat, action });
					}
					Ok(ClientMsg::Hello { .. }) => {}
					Err(_) => break,
				}
			}
		}
	}
	let _ = connection.close(0u32.into(), b"bye");
	let _ = events.send(ConnEvent::Disconnected { conn_id, seat });
}
