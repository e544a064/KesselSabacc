use anyhow::Context;
use anyhow::Result;
use kessel_proto::MAX_FRAME_BYTES;
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::AsyncRead;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWrite;
use tokio::io::AsyncWriteExt;

/// Length-prefixed postcard framing: 4-byte little-endian length followed by the payload.
pub async fn write_frame<T: Serialize, W: AsyncWrite + Unpin>(writer: &mut W, value: &T) -> Result<()> {
	let payload = postcard::to_stdvec(value).context("encode frame")?;
	anyhow::ensure!(payload.len() <= MAX_FRAME_BYTES, "frame too large");
	let length = (payload.len() as u32).to_le_bytes();
	writer.write_all(&length).await.context("write frame length")?;
	writer.write_all(&payload).await.context("write frame body")?;
	writer.flush().await.context("flush frame")?;
	Ok(())
}

pub async fn read_frame<T: DeserializeOwned, R: AsyncRead + Unpin>(reader: &mut R) -> Result<T> {
	let mut length_bytes = [0u8; 4];
	reader.read_exact(&mut length_bytes).await.context("read frame length")?;
	let length = u32::from_le_bytes(length_bytes) as usize;
	anyhow::ensure!(length <= MAX_FRAME_BYTES, "frame too large: {length} bytes");
	let mut payload = vec![0u8; length];
	reader.read_exact(&mut payload).await.context("read frame body")?;
	let value = postcard::from_bytes(&payload).context("decode frame")?;
	Ok(value)
}

#[cfg(test)]
mod tests {
	use super::read_frame;
	use super::write_frame;
	use kessel_core::Action;
	use kessel_core::ShiftToken;
	use kessel_proto::ClientMsg;
	use kessel_proto::PROTOCOL_VERSION;

	#[tokio::test]
	async fn frames_round_trip_over_a_duplex_stream() {
		let (mut client, mut host) = tokio::io::duplex(64 * 1024);
		let sent = ClientMsg::Hello { protocol_version: PROTOCOL_VERSION, name: "Han".to_string() };
		write_frame(&mut client, &sent).await.expect("write hello");
		let action = ClientMsg::Action {
			action: Action::PickTokens {
				tokens: [ShiftToken::FreeDraw, ShiftToken::Refund, ShiftToken::Embargo],
			},
		};
		write_frame(&mut client, &action).await.expect("write action");
		let first: ClientMsg = read_frame(&mut host).await.expect("read hello");
		let second: ClientMsg = read_frame(&mut host).await.expect("read action");
		assert_eq!(first, sent);
		assert_eq!(second, action);
	}
}
