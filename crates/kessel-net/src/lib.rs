#![allow(unused_parens)]

//! Networking for Kessel Sabacc: an authoritative host and lightweight clients over iroh.

pub use client::ClientEvent;
pub use client::ClientHandle;
pub use client::ClientStatus;
pub use client::spawn_client_online;
pub use client::spawn_client_with_endpoint;
pub use host::HostEvent;
pub use host::HostHandle;
pub use host::HostSettings;
pub use host::SeatChoice;
pub use host::run_host;
pub use host::spawn_host;
pub use invite::InviteError;
pub use invite::encode_invite;
pub use invite::parse_invite;

pub mod client;
pub mod host;
pub mod invite;
pub mod wire;

#[cfg(test)]
mod tests;
