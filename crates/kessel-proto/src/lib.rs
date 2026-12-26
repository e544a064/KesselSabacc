#![allow(unused_parens)]

//! Wire messages shared by host and client. Only redacted `PlayerView`s ever travel
//! from host to client; clients send actions that the host validates.

use kessel_core::Action;
use kessel_core::GameConfig;
use kessel_core::PlayerView;
use serde::Deserialize;
use serde::Serialize;

pub const PROTOCOL_VERSION: u16 = 1;
pub const ALPN: &[u8] = b"kessel-sabacc/1";
pub const MAX_FRAME_BYTES: usize = 1 << 20;

/// What sits in a seat.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SeatKind {
	Human,
	Bot,
	Open,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatInfo {
	pub kind: SeatKind,
	pub name: String,
	pub connected: bool,
}

/// Lobby state as shown to the host UI and every connected client.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyState {
	pub host_name: String,
	pub invite: String,
	pub config: GameConfig,
	pub seats: Vec<SeatInfo>,
	pub started: bool,
}

/// Client to host.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientMsg {
	Hello { protocol_version: u16, name: String },
	Action { action: Action },
}

/// Host to client. Every game message is a whole redacted view for the receiving seat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostMsg {
	Welcome { protocol_version: u16, seat: u8, host_name: String },
	Rejected { reason: String },
	Lobby(LobbyState),
	View(Box<PlayerView>),
	SeatUpdate { seat: u8, name: String, is_bot: bool, connected: bool },
	Notice { text: String },
}
