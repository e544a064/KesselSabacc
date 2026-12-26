use std::fmt;

use iroh::EndpointAddr;
use iroh::EndpointId;
use iroh::SecretKey;

/// Invites now carry the host's full endpoint address (node id + relay + direct addresses),
/// so joining does not depend on DNS discovery records having propagated yet.
pub const INVITE_PREFIX: &str = "kessel2:";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InviteError;

impl fmt::Display for InviteError {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "not a valid Kessel Sabacc invite code")
	}
}

impl std::error::Error for InviteError {}

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

fn base32_encode(bytes: &[u8]) -> String {
	let mut out = String::with_capacity(bytes.len() * 8 / 5 + 2);
	let mut buffer: u32 = 0;
	let mut bits: u32 = 0;
	for byte in bytes {
		buffer = (buffer << 8) | u32::from(*byte);
		bits += 8;
		while bits >= 5 {
			bits -= 5;
			out.push(ALPHABET[((buffer >> bits) & 31) as usize] as char);
		}
	}
	if bits > 0 {
		out.push(ALPHABET[((buffer << (5 - bits)) & 31) as usize] as char);
	}
	out
}

fn base32_decode(text: &str) -> Result<Vec<u8>, InviteError> {
	let mut out = Vec::with_capacity(text.len() * 5 / 8);
	let mut buffer: u32 = 0;
	let mut bits: u32 = 0;
	for ch in text.bytes() {
		let value = match ch {
			b'a'..=b'z' => ch - b'a',
			b'2'..=b'7' => ch - b'2' + 26,
			_ => return Err(InviteError),
		};
		buffer = (buffer << 5) | u32::from(value);
		bits += 5;
		if bits >= 8 {
			bits -= 8;
			out.push(((buffer >> bits) & 0xff) as u8);
		}
	}
	Ok(out)
}

/// Encode a host endpoint address as a copy/paste friendly invite.
pub fn encode_invite(addr: &EndpointAddr) -> String {
	let bytes = postcard::to_stdvec(addr).unwrap_or_default();
	let raw = base32_encode(&bytes);
	let mut grouped = String::with_capacity(raw.len() + raw.len() / 8 + INVITE_PREFIX.len());
	for (index, ch) in raw.chars().enumerate() {
		if index > 0 && index % 8 == 0 {
			grouped.push('-');
		}
		grouped.push(ch);
	}
	format!("{INVITE_PREFIX}{grouped}")
}

/// Accepts the grouped invite in any case and with stray spaces or dashes.
pub fn parse_invite(text: &str) -> Result<EndpointAddr, InviteError> {
	let lowered = text.trim().to_ascii_lowercase();
	let stripped = lowered.strip_prefix(INVITE_PREFIX).ok_or(InviteError)?;
	let cleaned: String = (
		stripped
		. chars()
		. filter(|ch| !ch.is_whitespace() && *ch != '-')
		. collect()
	);
	if cleaned.is_empty() {
		return Err(InviteError);
	}
	let bytes = base32_decode(&cleaned)?;
	let addr: EndpointAddr = postcard::from_bytes(&bytes).map_err(|_| InviteError)?;
	if addr.id.as_bytes().iter().all(|byte| *byte == 0) {
		return Err(InviteError);
	}
	Ok(addr)
}

/// Persistent identity: the secret key doubles as the node id (public key).
pub fn generate_identity() -> SecretKey {
	SecretKey::generate()
}

pub fn node_id_of(identity: &SecretKey) -> EndpointId {
	identity.public()
}

#[cfg(test)]
mod tests {
	use std::net::IpAddr;
	use std::net::Ipv4Addr;
	use std::net::SocketAddr;

	use super::encode_invite;
	use super::parse_invite;
	use iroh::EndpointAddr;
	use iroh::SecretKey;

	fn sample_addr() -> EndpointAddr {
		let key = SecretKey::generate();
		EndpointAddr::new(key.public())
		. with_relay_url("https://use1-1.relay.n0.iroh.link/".parse().expect("relay url"))
		. with_ip_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20)), 4040))
		. with_ip_addr(SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 7)), 4040))
	}

	#[test]
	fn invite_round_trip_is_forgiving_about_formatting() {
		let addr = sample_addr();
		let invite = encode_invite(&addr);
		assert!(invite.starts_with("kessel2:"));
		println!("sample invite ({} chars): {invite}", invite.len());
		assert_eq!(parse_invite(&invite).expect("grouped"), addr);
		let spaced = format!("  {}  ", invite.replace('-', " - ").to_ascii_uppercase());
		assert_eq!(parse_invite(&spaced).expect("messy"), addr);
		// A watermarked earlier version must be rejected with a clear error.
		assert!(parse_invite("kessel1:hello").is_err());
	}

	#[test]
	fn garbage_is_rejected() {
		assert!(parse_invite("").is_err());
		assert!(parse_invite("kessel2:hello").is_err());
		assert!(parse_invite("not an invite").is_err());
		assert!(parse_invite("kessel2:").is_err());
	}

	#[test]
	fn different_keys_give_different_invites() {
		let a = encode_invite(&EndpointAddr::new(SecretKey::generate().public()));
		let b = encode_invite(&EndpointAddr::new(SecretKey::generate().public()));
		assert_ne!(a, b);
	}
}
