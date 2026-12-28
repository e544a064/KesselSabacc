use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::net::SocketAddr;
use std::time::Duration;

use iroh::Endpoint;
use iroh::EndpointAddr;
use iroh::SecretKey;
use iroh::endpoint::presets;
use kessel_core::Action;
use kessel_core::PlayerView;
use kessel_core::ViewPhase;
use kessel_proto::ALPN;
use kessel_proto::SeatKind;
use tokio::sync::mpsc;
use tokio::time::timeout;

use crate::client::ClientEvent;
use crate::client::ClientHandle;
use crate::client::ClientStatus;
use crate::client::spawn_client_online;
use crate::client::spawn_client_with_endpoint;
use crate::host::HostEvent;
use crate::host::HostHandle;
use crate::host::HostSettings;
use crate::host::SeatChoice;
use crate::host::run_host;
use crate::invite::parse_invite;

const WAIT: Duration = Duration::from_secs(15);

/// A local-only iroh endpoint: no relays, no discovery, bound to loopback.
async fn offline_endpoint(secret: SecretKey) -> Endpoint {
	Endpoint::builder(presets::Minimal)
	. secret_key(secret)
	. alpns(vec![ALPN.to_vec()])
	. bind_addr("127.0.0.1:0")
	. expect("valid bind address")
	. bind()
	. await
	. expect("bind endpoint")
}

fn direct_addr(endpoint: &Endpoint) -> EndpointAddr {
	let port = (
		endpoint
		. bound_sockets()
		. iter()
		. find_map(|addr| match addr {
			SocketAddr::V4(v4) => Some(v4.port()),
			_ => None,
		})
		. expect("ipv4 socket")
	);
	EndpointAddr::new(endpoint.id()).with_ip_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
}

async fn next_host_event(host: &mut HostHandle) -> HostEvent {
	timeout(WAIT, async {
		loop {
			if let Some(event) = host.events.recv().await {
				return event;
			}
		}
	})
	. await
	. expect("host event timed out")
}

async fn next_client_event(client: &mut ClientHandle) -> ClientEvent {
	timeout(WAIT, async {
		loop {
			if let Some(event) = client.events.recv().await {
				return event;
			}
		}
	})
	. await
	. expect("client event timed out")
}

async fn wait_host_lobby(
	host: &mut HostHandle,
	predicate: impl Fn(&kessel_proto::LobbyState) -> bool,
) -> kessel_proto::LobbyState {
	loop {
		if let HostEvent::Lobby(lobby) = next_host_event(host).await {
			if predicate(&lobby) {
				return lobby;
			}
		}
	}
}

async fn wait_host_view(host: &mut HostHandle, predicate: impl Fn(&PlayerView) -> bool) -> PlayerView {
	loop {
		if let HostEvent::View(view) = next_host_event(host).await {
			if predicate(&view) {
				return view;
			}
		}
	}
}

async fn wait_client_view(client: &mut ClientHandle, predicate: impl Fn(&PlayerView) -> bool) -> PlayerView {
	loop {
		match next_client_event(client).await {
			ClientEvent::View(view) if predicate(&view) => return view,
			ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => panic!("client gave up: {reason}"),
			ClientEvent::Notice(text) => panic!("client notice: {text}"),
			_ => {}
		}
	}
}

async fn wait_client_online(client: &mut ClientHandle) -> u8 {
	loop {
		match next_client_event(client).await {
			ClientEvent::Status(ClientStatus::Online { seat }) => return seat,
			ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => panic!("client gave up: {reason}"),
			_ => {}
		}
	}
}

async fn wait_client_lobby(
	client: &mut ClientHandle,
	predicate: impl Fn(&kessel_proto::LobbyState) -> bool,
) -> kessel_proto::LobbyState {
	loop {
		match next_client_event(client).await {
			ClientEvent::Lobby(lobby) if predicate(&lobby) => return lobby,
			ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => panic!("client gave up: {reason}"),
			_ => {}
		}
	}
}

fn drive_action(view: &PlayerView) -> Option<Action> {
	if view.can_continue() {
		return Some(Action::Continue);
	}
	kessel_bot::choose_action(view)
}

fn decision_key(view: &PlayerView) -> (u32, u8, u8, u8, bool, bool, [u8; 2], bool) {
	let active = view.active.unwrap_or(u8::MAX);
	let turns = view.players.get(usize::from(active)).map(|player| player.turns_taken).unwrap_or(0);
	let mut dice = [0u8; 2];
	let phase = match &view.phase {
		ViewPhase::TokenPick => 0,
		ViewPhase::Turn => 1,
		ViewPhase::Discard { .. } => 2,
		ViewPhase::TokenRoll { dice: rolled, .. } => {
			dice = *rolled;
			3
		}
		ViewPhase::Reveal => {
			if let Some(offer) = view.dice_offer {
				dice = offer.dice;
			}
			4
		}
		ViewPhase::RoundEnd => 5,
		ViewPhase::GameOver => 6,
	};
	(
		view.round,
		phase,
		active,
		turns,
		view.your_picked,
		view.pending_draw.is_some(),
		dice,
		view.turn_token_played,
	)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn host_and_client_play_a_full_game_with_reconnect_and_redacted_views() {
	let runtime = tokio::runtime::Handle::current();
	let settings = HostSettings {
		seats: 3,
		starting_chips: 6,
		early_reveal_on_all_stand: false,
		buy_in_credits: 100,
		bot_delay_ms: 0,
	};
	let host_endpoint = offline_endpoint(SecretKey::generate()).await;
	let host_addr = direct_addr(&host_endpoint);
	let (event_tx, event_rx) = mpsc::unbounded_channel();
	let (command_tx, command_rx) = mpsc::unbounded_channel();
	let host_task = tokio::spawn(run_host(host_endpoint, "Host".to_string(), settings, event_tx, command_rx));
	let mut host = HostHandle { commands: command_tx, events: event_rx };

	// Lobby starts as host + two bots. Opening seat 2 lets a human join.
	let initial = wait_host_lobby(&mut host, |_| true).await;
	assert_eq!(initial.seats.len(), 3);
	assert_eq!(initial.seats[0].kind, SeatKind::Human);
	assert_eq!(initial.seats[1].kind, SeatKind::Bot);
	assert_eq!(initial.seats[2].kind, SeatKind::Bot);
	assert!(parse_invite(&initial.invite).is_ok(), "lobby invite parses");
	host.set_seat_choice(2, SeatChoice::Open);
	let _ = wait_host_lobby(&mut host, |lobby| lobby.seats[2].kind == SeatKind::Open).await;

	// A human joins the open seat and the host approves.
	let leia_secret = SecretKey::generate();
	let leia_endpoint = offline_endpoint(leia_secret.clone()).await;
	let mut leia = spawn_client_with_endpoint(&runtime, leia_endpoint, host_addr.clone(), "Leia".to_string());
	let request_id = loop {
		if let HostEvent::JoinRequest { request_id, name, .. } = next_host_event(&mut host).await {
			assert_eq!(name, "Leia");
			break request_id;
		}
	};
	host.approve_join(request_id, 2);
	assert_eq!(wait_client_online(&mut leia).await, 2);
	let lobby = wait_client_lobby(&mut leia, |lobby| lobby.seats[2].connected).await;
	assert_eq!(lobby.seats[2].kind, SeatKind::Human);
	assert_eq!(lobby.seats[2].name, "Leia");
	let _ = wait_host_lobby(
		&mut host,
		|lobby| lobby.seats[2].kind == SeatKind::Human && lobby.seats[2].connected,
	).await;

	// A third party finds the table full and is rejected without troubling the host.
	let extra_endpoint = offline_endpoint(SecretKey::generate()).await;
	let mut extra = spawn_client_with_endpoint(
		&runtime,
		extra_endpoint,
		host_addr.clone(),
		"Rando".to_string(),
	);
	loop {
		match next_client_event(&mut extra).await {
			ClientEvent::Rejected(reason) => {
				assert!(reason.contains("full"), "unexpected rejection: {reason}");
				break;
			}
			ClientEvent::Status(_) => {}
			other => panic!("expected rejection, got {other:?}"),
		}
	}

	// Start the game. Bots draft their tokens automatically; host and Leia get TokenPick views.
	host.start_game(42);
	let host_pick_view = wait_host_view(&mut host, |view| matches!(view.phase, ViewPhase::TokenPick)).await;
	assert_eq!(host_pick_view.you, 0);
	assert!(!host_pick_view.your_picked);
	let first_leia_view = wait_client_view(&mut leia, |view| matches!(
		view.phase,
		ViewPhase::TokenPick,
	)).await;
	assert_eq!(first_leia_view.you, 2);
	assert!(!first_leia_view.your_picked);
	assert!(first_leia_view.your_hand.is_none(), "no cards are dealt before tokens are picked");
	assert!(first_leia_view.players.iter().all(|player| player.hand.is_none()));

	// Leia's app dies before picking tokens. The host keeps her seat and reports her offline.
	leia.shutdown();
	drop(leia);
	let offline = loop {
		if let HostEvent::SeatUpdate { seat, name, is_bot, connected } = next_host_event(&mut host).await {
			if seat == 2 {
				break (name, is_bot, connected);
			}
		}
	};
	assert_eq!(offline, ("Leia".to_string(), false, false));

	// Leia reopens the app: same identity, so the host puts her straight back in seat 2.
	let leia_endpoint_2 = offline_endpoint(leia_secret.clone()).await;
	let mut leia = spawn_client_with_endpoint(
		&runtime,
		leia_endpoint_2,
		host_addr.clone(),
		"Leia".to_string(),
	);
	assert_eq!(wait_client_online(&mut leia).await, 2, "reconnect needs no approval");
	let resync = wait_client_view(&mut leia, |view| matches!(view.phase, ViewPhase::TokenPick)).await;
	assert_eq!(resync.you, 2);
	let pick = kessel_bot::choose_action(&resync).expect("Leia picks tokens");
	assert!(matches!(pick, Action::PickTokens { .. }));
	leia.send_action(pick);

	// The host plays its own tokens as well.
	let host_pick = kessel_bot::choose_action(&host_pick_view).expect("host picks tokens");
	assert!(matches!(host_pick, Action::PickTokens { .. }));
	host.send_action(host_pick);

	// Drive both human seats with the bot heuristic until the game is over.
	let mut final_host: Option<PlayerView> = None;
	let mut final_leia: Option<PlayerView> = None;
	let mut host_last_decision = Some(decision_key(&host_pick_view));
	let mut leia_last_decision = Some(decision_key(&resync));
	let mut checked_turns = 0usize;
	let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
	while final_host.is_none() || final_leia.is_none() {
		tokio::select! {
			event = host.events.recv() => {
				match event {
					Some(HostEvent::View(view)) => {
						if final_host.is_none() {
							if let Some(action) = drive_action(&view) {
								let key = decision_key(&view);
								if host_last_decision != Some(key) {
									host_last_decision = Some(key);
									host.send_action(action);
								}
							}
							if matches!(view.phase, ViewPhase::GameOver) {
								final_host = Some(view);
							}
						}
					}
					Some(HostEvent::Notice(text)) => panic!("host notice: {text}"),
					Some(HostEvent::Error(text)) => panic!("host error: {text}"),
					Some(_) => {}
					None => panic!("host events closed"),
				}
			}
			event = leia.events.recv() => {
				match event {
					Some(ClientEvent::View(view)) => {
						if final_leia.is_none() {
							// A client only ever receives its own hand; opponents' hands appear only at reveal.
							assert!(
								view
								. players
								. iter()
								. all(
									|player| player.hand.is_none()
									|| matches!(view.phase, ViewPhase::Reveal | ViewPhase::RoundEnd),
								),
							);
							assert_eq!(view.you, 2);
							if let Some(action) = drive_action(&view) {
								let key = decision_key(&view);
								if leia_last_decision != Some(key) {
									leia_last_decision = Some(key);
									leia.send_action(action);
								}
							}
							if (
								matches!(
									view.phase,
									ViewPhase::Turn | ViewPhase::Discard { .. } | ViewPhase::TokenRoll { .. },
								)
							) {
								checked_turns += 1;
							}
							if matches!(view.phase, ViewPhase::GameOver) {
								final_leia = Some(view);
							}
						}
					}
					Some(ClientEvent::Notice(text)) => panic!("client notice: {text}"),
					Some(ClientEvent::Rejected(reason)) => panic!("client rejected: {reason}"),
					Some(ClientEvent::Lost(reason)) => panic!("client lost: {reason}"),
					Some(_) => {}
					None => panic!("client events closed"),
				}
			}
			_ = tokio::time::sleep_until(deadline) => panic!("game did not finish within 60 seconds"),
		}
	}
	let final_host = final_host.expect("host result");
	let final_leia = final_leia.expect("client result");
	assert!(checked_turns > 0, "client saw live turns");
	assert_eq!(
		final_host.outcome.as_ref().map(|o| &o.winners),
		final_leia.outcome.as_ref().map(|o| &o.winners),
	);
	assert_eq!(final_host.round, final_leia.round);
	assert_eq!(final_leia.players.len(), 3);
	assert!(final_leia.last_round.is_some(), "round summary travels to the client");
	let outcome = final_leia.outcome.expect("outcome");
	assert!(!outcome.winners.is_empty());

	host.shutdown();
	leia.shutdown();
	let _ = timeout(WAIT, host_task).await.expect("host task did not stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn host_can_decline_a_join_request_and_bad_invites_are_rejected_locally() {
	let runtime = tokio::runtime::Handle::current();

	// Invalid invite text never touches the network.
	let mut invalid = spawn_client_online(
		&runtime,
		SecretKey::generate(),
		"definitely not an invite".to_string(),
		"X".to_string(),
	);
	loop {
		match next_client_event(&mut invalid).await {
			ClientEvent::Rejected(reason) => {
				assert!(reason.contains("invite"), "unexpected reason: {reason}");
				break;
			}
			ClientEvent::Status(_) => {}
			other => panic!("expected local rejection, got {other:?}"),
		}
	}

	let settings = (
		HostSettings {
			seats: 2,
			starting_chips: 6,
			early_reveal_on_all_stand: false,
			buy_in_credits: 100,
			bot_delay_ms: 0,
		}
	);
	let host_endpoint = offline_endpoint(SecretKey::generate()).await;
	let host_addr = direct_addr(&host_endpoint);
	let (event_tx, event_rx) = mpsc::unbounded_channel();
	let (command_tx, command_rx) = mpsc::unbounded_channel();
	let host_task = tokio::spawn(run_host(host_endpoint, "Host".to_string(), settings, event_tx, command_rx));
	let mut host = HostHandle { commands: command_tx, events: event_rx };
	let _ = wait_host_lobby(&mut host, |_| true).await;
	host.set_seat_choice(1, SeatChoice::Open);
	let _ = wait_host_lobby(&mut host, |lobby| lobby.seats[1].kind == SeatKind::Open).await;

	let stranger_endpoint = offline_endpoint(SecretKey::generate()).await;
	let mut stranger = (
		spawn_client_with_endpoint(&runtime, stranger_endpoint, host_addr.clone(), "Stranger".to_string())
	);
	let request_id = loop {
		if let HostEvent::JoinRequest { request_id, name, .. } = next_host_event(&mut host).await {
			assert_eq!(name, "Stranger");
			break request_id;
		}
	};
	host.reject_join(request_id);
	loop {
		match next_client_event(&mut stranger).await {
			ClientEvent::Rejected(reason) => {
				assert!(reason.contains("declined"), "unexpected reason: {reason}");
				break;
			}
			ClientEvent::Status(_) => {}
			other => panic!("expected rejection, got {other:?}"),
		}
	}
	// The seat is still open after a decline and no game can start while it is open.
	host.start_game(1);
	match next_host_event(&mut host).await {
		HostEvent::Notice(text) => assert!(text.contains("Every seat"), "unexpected notice: {text}"),
		other => panic!("expected a notice about open seats, got {other:?}"),
	}
	host.shutdown();
	let _ = timeout(WAIT, host_task).await.expect("host task did not stop");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "needs internet access to the public n0 relay and discovery services"]
async fn n0_bind_smoke() {
	let started = std::time::Instant::now();
	let result = Endpoint::builder(presets::N0).secret_key(SecretKey::generate()).bind().await;
	match result {
		Ok(endpoint) => {
			eprintln!("N0 bind ok in {:?}: {}", started.elapsed(), endpoint.id().fmt_short());
			let online = tokio::time::timeout(Duration::from_secs(20), endpoint.online()).await;
			eprintln!("online after {:?}: {:?}", started.elapsed(), online.is_ok());
			eprintln!("addr: {:?}", endpoint.addr());
			endpoint.close().await;
		}
		Err(err) => eprintln!("N0 bind failed in {:?}: {err}", started.elapsed()),
	}
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "needs internet access to the public n0 relay and discovery services"]
async fn online_invite_join_works_over_n0_discovery() {
	let runtime = tokio::runtime::Handle::current();
	let long = Duration::from_secs(60);
	let settings = (
		HostSettings {
			seats: 2,
			starting_chips: 6,
			early_reveal_on_all_stand: false,
			buy_in_credits: 100,
			bot_delay_ms: 0,
		}
	);
	let mut host = crate::host::spawn_host(&runtime, SecretKey::generate(), "Host".to_string(), settings);
	let initial = loop {
		match timeout(long, host.events.recv()).await.expect("host event timeout").expect("host channel") {
			HostEvent::Lobby(lobby) => break lobby,
			HostEvent::Error(err) => panic!("host error: {err}"),
			_ => {}
		}
	};
	eprintln!("host online, invite {}", initial.invite);
	host.set_seat_choice(1, SeatChoice::Open);
	let _ = wait_host_lobby(&mut host, |lobby| lobby.seats[1].kind == SeatKind::Open).await;
	// The client only gets the pasted invite string: it must resolve the host through n0 discovery.
	let mut client = spawn_client_online(
		&runtime,
		SecretKey::generate(),
		initial.invite.clone(),
		"Leia".to_string(),
	);
	let request_id = loop {
		tokio::select! {
			event = timeout(long, host.events.recv()) => {
				match event.expect("host timeout").expect("host channel") {
					HostEvent::JoinRequest { request_id, name, .. } => {
						assert_eq!(name, "Leia");
						break request_id;
					}
					HostEvent::Error(err) => panic!("host error: {err}"),
					_ => {}
				}
			}
			event = timeout(long, client.events.recv()) => {
				match event.expect("client timeout").expect("client channel") {
					ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => {
						panic!("client gave up before approval: {reason}")
					}
					ClientEvent::Status(status) => eprintln!("client status: {status:?}"),
					other => eprintln!("client event before approval: {other:?}"),
				}
			}
		}
	};
	eprintln!("host got join request");
	host.approve_join(request_id, 1);
	eprintln!("approved, waiting for client");
	let seat = loop {
		match timeout(
			long,
			client.events.recv(),
		).await.expect("client event timeout").expect("client channel") {
			ClientEvent::Status(ClientStatus::Online { seat }) => break seat,
			ClientEvent::Rejected(reason) | ClientEvent::Lost(reason) => panic!("client gave up: {reason}"),
			_ => {}
		}
	};
	assert_eq!(seat, 1);
	let lobby = wait_client_lobby(&mut client, |lobby| lobby.seats[1].connected).await;
	assert_eq!(lobby.seats[1].name, "Leia");
	host.shutdown();
	client.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejoining_a_running_game_with_a_new_identity_is_rejected() {
	let runtime = tokio::runtime::Handle::current();
	let settings = (
		HostSettings {
			seats: 2,
			starting_chips: 6,
			early_reveal_on_all_stand: false,
			buy_in_credits: 100,
			bot_delay_ms: 0,
		}
	);
	let host_endpoint = offline_endpoint(SecretKey::generate()).await;
	let host_addr = direct_addr(&host_endpoint);
	let (event_tx, event_rx) = mpsc::unbounded_channel();
	let (command_tx, command_rx) = mpsc::unbounded_channel();
	let host_task = tokio::spawn(run_host(host_endpoint, "Host".to_string(), settings, event_tx, command_rx));
	let mut host = HostHandle { commands: command_tx, events: event_rx };
	let _ = wait_host_lobby(&mut host, |_| true).await;
	host.start_game(7);
	let _ = wait_host_view(&mut host, |view| matches!(view.phase, ViewPhase::TokenPick)).await;

	let stranger_endpoint = offline_endpoint(SecretKey::generate()).await;
	let mut stranger = spawn_client_with_endpoint(
		&runtime,
		stranger_endpoint,
		host_addr.clone(),
		"Late".to_string(),
	);
	loop {
		match next_client_event(&mut stranger).await {
			ClientEvent::Rejected(reason) => {
				assert!(reason.contains("in progress"), "unexpected reason: {reason}");
				break;
			}
			ClientEvent::Status(_) => {}
			other => panic!("expected rejection, got {other:?}"),
		}
	}
	host.shutdown();
	let _ = timeout(WAIT, host_task).await.expect("host task did not stop");
}
