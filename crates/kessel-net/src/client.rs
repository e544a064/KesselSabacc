use std::time::Duration;

use iroh::Endpoint;
use iroh::EndpointAddr;
use iroh::SecretKey;
use iroh::endpoint::Connection;
use iroh::endpoint::RecvStream;
use iroh::endpoint::SendStream;
use iroh::endpoint::presets;
use kessel_core::Action;
use kessel_core::PlayerView;
use kessel_proto::ALPN;
use kessel_proto::ClientMsg;
use kessel_proto::HostMsg;
use kessel_proto::LobbyState;
use kessel_proto::PROTOCOL_VERSION;
use tokio::sync::mpsc;

use crate::invite::parse_invite;
use crate::wire::read_frame;
use crate::wire::write_frame;

const MAX_RECONNECT_ATTEMPTS: u32 = 12;
const RETRY_DELAY: Duration = Duration::from_millis(900);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientStatus {
	Connecting,
	Online { seat: u8 },
	Reconnecting { attempt: u32 },
}

#[derive(Clone, Debug)]
pub enum ClientEvent {
	Status(ClientStatus),
	Lobby(LobbyState),
	View(PlayerView),
	SeatUpdate { seat: u8, name: String, is_bot: bool, connected: bool },
	Notice(String),
	/// The join failed or the host refused us (bad invite, wrong version, declined, table full).
	Rejected(String),
	/// We were connected before, and now the session is gone for good (host closed, seat gone).
	Lost(String),
}

pub(crate) enum ClientCommand {
	Action(Action),
	Shutdown,
}

/// UI-side handle to a client task. Poll `events` for lobby/game updates.
pub struct ClientHandle {
	pub(crate) commands: mpsc::UnboundedSender<ClientCommand>,
	pub events: mpsc::UnboundedReceiver<ClientEvent>,
}

impl ClientHandle {
	pub fn send_action(&self, action: Action) {
		let _ = self.commands.send(ClientCommand::Action(action));
	}

	pub fn shutdown(&self) {
		let _ = self.commands.send(ClientCommand::Shutdown);
	}

	pub fn try_event(&mut self) -> Option<ClientEvent> {
		self.events.try_recv().ok()
	}
}

/// Join a host over the global iroh network using a pasted invite code.
pub fn spawn_client_online(
	runtime: &tokio::runtime::Handle,
	identity: SecretKey,
	invite: String,
	display_name: String,
) -> ClientHandle {
	let (command_tx, command_rx) = mpsc::unbounded_channel();
	let (event_tx, event_rx) = mpsc::unbounded_channel();
	runtime.spawn(async move {
		let target = match parse_invite(&invite) {
			Ok(addr) => addr,
			Err(err) => {
				let _ = event_tx.send(ClientEvent::Rejected(err.to_string()));
				return;
			}
		};
		let builder = Endpoint::builder(presets::N0).secret_key(identity);
		match builder.bind().await {
			Ok(endpoint) => run_client(endpoint, target, display_name, command_rx, event_tx).await,
			Err(err) => {
				let _ = event_tx.send(ClientEvent::Rejected(format!("Could not start networking: {err}")));
			}
		}
	});
	ClientHandle { commands: command_tx, events: event_rx }
}

/// Join a host whose full address is already known (used by tests and direct/local play).
pub fn spawn_client_with_endpoint(
	runtime: &tokio::runtime::Handle,
	endpoint: Endpoint,
	target: EndpointAddr,
	display_name: String,
) -> ClientHandle {
	let (command_tx, command_rx) = mpsc::unbounded_channel();
	let (event_tx, event_rx) = mpsc::unbounded_channel();
	runtime.spawn(async move {
		run_client(endpoint, target, display_name, command_rx, event_tx).await;
	});
	ClientHandle { commands: command_tx, events: event_rx }
}

fn report_failure(events: &mpsc::UnboundedSender<ClientEvent>, established: bool, message: String) {
	if established {
		let _ = events.send(ClientEvent::Lost(message));
	} else {
		let _ = events.send(ClientEvent::Rejected(message));
	}
}

enum SessionEnd {
	Shutdown,
	Lost,
}

enum EstablishError {
	Rejected(String),
	Transport(String),
}

struct WelcomeInfo {
	seat: u8,
}

fn forward_host_message(message: HostMsg, events: &mpsc::UnboundedSender<ClientEvent>) {
	match message {
		HostMsg::Welcome { .. } => {}
		HostMsg::Rejected { reason } => {
			let _ = events.send(ClientEvent::Rejected(reason));
		}
		HostMsg::Lobby(lobby) => {
			let _ = events.send(ClientEvent::Lobby(lobby));
		}
		HostMsg::View(view) => {
			let _ = events.send(ClientEvent::View(*view));
		}
		HostMsg::SeatUpdate { seat, name, is_bot, connected } => {
			let _ = events.send(ClientEvent::SeatUpdate { seat, name, is_bot, connected });
		}
		HostMsg::Notice { text } => {
			let _ = events.send(ClientEvent::Notice(text));
		}
	}
}

async fn wait_or_shutdown(commands: &mut mpsc::UnboundedReceiver<ClientCommand>) -> bool {
	tokio::select! {
		_ = tokio::time::sleep(RETRY_DELAY) => {
			// Actions queued while offline are dropped so they cannot fire later against a new state.
			while let Ok(command) = commands.try_recv() {
				if matches!(command, ClientCommand::Shutdown) {
					return true;
				}
			}
			false
		}
		command = commands.recv() => matches!(command, Some(ClientCommand::Shutdown) | None),
	}
}

async fn run_client(
	endpoint: Endpoint,
	target: EndpointAddr,
	display_name: String,
	mut commands: mpsc::UnboundedReceiver<ClientCommand>,
	events: mpsc::UnboundedSender<ClientEvent>,
) {
	let mut established = false;
	let mut attempt: u32 = 0;
	loop {
		let status = if established {
			ClientStatus::Reconnecting { attempt }
		} else {
			ClientStatus::Connecting
		};
		let _ = events.send(ClientEvent::Status(status));
		let timeout_secs = if established { 4 } else { 20 };
		let outcome =
			tokio::time::timeout(Duration::from_secs(timeout_secs), establish(
				&endpoint,
				&target,
				&display_name,
			)).await;
		let (connection, mut send, mut recv, welcome) = match outcome {
			Ok(Ok(session)) => session,
			Ok(Err(EstablishError::Rejected(reason))) => {
				report_failure(&events, established, reason);
				let _ = endpoint.close().await;
				return;
			}
			Ok(Err(EstablishError::Transport(err))) => {
				if !established {
					report_failure(&events, false, format!("Could not reach the host: {err}"));
					let _ = endpoint.close().await;
					return;
				}
				attempt += 1;
				if attempt > MAX_RECONNECT_ATTEMPTS {
					report_failure(&events, true, "The host is no longer reachable.".to_string());
					let _ = endpoint.close().await;
					return;
				}
				if wait_or_shutdown(&mut commands).await {
					let _ = endpoint.close().await;
					return;
				}
				continue;
			}
			Err(_) => {
				if !established {
					report_failure(&events, false, "Timed out while reaching the host.".to_string());
					let _ = endpoint.close().await;
					return;
				}
				attempt += 1;
				if attempt > MAX_RECONNECT_ATTEMPTS {
					report_failure(&events, true, "The host is no longer reachable.".to_string());
					let _ = endpoint.close().await;
					return;
				}
				if wait_or_shutdown(&mut commands).await {
					let _ = endpoint.close().await;
					return;
				}
				continue;
			}
		};

		established = true;
		// Drop anything that queued while we were offline (unless it is a shutdown).
		let mut quit = false;
		while let Ok(command) = commands.try_recv() {
			if matches!(command, ClientCommand::Shutdown) {
				quit = true;
			}
		}
		if quit {
			let _ = connection.close(0u32.into(), b"bye");
			let _ = endpoint.close().await;
			return;
		}
		let _ = events.send(ClientEvent::Status(ClientStatus::Online { seat: welcome.seat }));
		let session = session_loop(&mut send, &mut recv, &mut commands, &events).await;
		let _ = connection.close(0u32.into(), b"bye");
		match session {
			SessionEnd::Shutdown => {
				let _ = endpoint.close().await;
				return;
			}
			SessionEnd::Lost => {
				attempt = 1;
				if wait_or_shutdown(&mut commands).await {
					let _ = endpoint.close().await;
					return;
				}
			}
		}
	}
}

async fn session_loop(
	send: &mut SendStream,
	recv: &mut RecvStream,
	commands: &mut mpsc::UnboundedReceiver<ClientCommand>,
	events: &mpsc::UnboundedSender<ClientEvent>,
) -> SessionEnd {
	loop {
		tokio::select! {
			command = commands.recv() => {
				match command {
					Some(ClientCommand::Action(action)) => {
						if write_frame(send, &ClientMsg::Action { action }).await.is_err() {
							return SessionEnd::Lost;
						}
					}
					Some(ClientCommand::Shutdown) | None => return SessionEnd::Shutdown,
				}
			}
			frame = read_frame::<HostMsg, _>(recv) => {
				match frame {
					Ok(message) => forward_host_message(message, events),
					Err(_) => return SessionEnd::Lost,
				}
			}
		}
	}
}

async fn establish(
	endpoint: &Endpoint,
	target: &EndpointAddr,
	display_name: &str,
) -> Result<(Connection, SendStream, RecvStream, WelcomeInfo), EstablishError> {
	let connection = (
		endpoint
		. connect(target.clone(), ALPN)
		. await
		. map_err(|err| EstablishError::Transport(err.to_string()))?
	);
	let (mut send, mut recv) = (
		connection
		. open_bi()
		. await
		. map_err(|err| EstablishError::Transport(err.to_string()))?
	);
	let hello = ClientMsg::Hello {
		protocol_version: PROTOCOL_VERSION,
		name: display_name.to_string(),
	};
	write_frame(&mut send, &hello)
	. await
	. map_err(|err| EstablishError::Transport(err.to_string()))?;
	let first: HostMsg = (
		read_frame(&mut recv)
		. await
		. map_err(|err| EstablishError::Transport(err.to_string()))?
	);
	match first {
		HostMsg::Welcome { protocol_version, seat, .. } => {
			if protocol_version != PROTOCOL_VERSION {
				return Err(EstablishError::Rejected(
					"Protocol version mismatch. Both sides need the same game version.".to_string(),
				));
			}
			Ok((connection, send, recv, WelcomeInfo { seat }))
		}
		HostMsg::Rejected { reason } => {
			connection.close(0u32.into(), b"rejected");
			Err(EstablishError::Rejected(reason))
		}
		other => Err(EstablishError::Transport(format!("Unexpected first message: {other:?}"))),
	}
}
