//! Frame splitter / prepender (`MessageDeserializer2` / `MessageSerializer2`)
//! and packet decoder / encoder (`MessageDeserializer` / `MessageSerializer`).
//!
//! A frame is `VarInt length (1..=3 bytes) + payload`; the payload is
//! `VarInt packet id + packet body`. The functions work on caller-owned
//! [`BytesMut`] buffers so a connection reuses the same allocations for its
//! whole lifetime; decoded frames are split off as zero-copy [`Bytes`].

use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::buffer::{PacketReader, PacketWrite, var_int_size};
use crate::error::ProtocolError;
use crate::packets::PacketSet;
use crate::state::ConnectionState;

/// Largest payload a three-byte length header can describe (`2^21 - 1`).
pub const MAX_FRAME_PAYLOAD: usize = 2_097_151;

/// `MessageDeserializer2.decode`: splits one length-prefixed frame off `src`.
///
/// Returns `Ok(None)` (leaving `src` untouched) until the whole frame has
/// arrived. A header whose third byte still has the continuation bit set is
/// `"length wider than 21-bit"`. Empty frames are returned as empty [`Bytes`];
/// [`decode_packet`] skips them like vanilla.
pub fn split_frame(src: &mut BytesMut) -> Result<Option<Bytes>, ProtocolError> {
    for i in 0..3 {
        let Some(&byte) = src.get(i) else {
            return Ok(None);
        };
        if byte & 0x80 == 0 {
            // A header of at most three bytes always fits 21 bits.
            let mut len = 0usize;
            for (shift, b) in src[..=i].iter().enumerate() {
                len |= usize::from(b & 0x7F) << (shift * 7);
            }
            let header = i + 1;
            if src.len() - header < len {
                return Ok(None);
            }
            src.advance(header);
            return Ok(Some(src.split_to(len).freeze()));
        }
    }
    Err(ProtocolError::FrameLengthTooWide)
}

/// `MessageSerializer2.encode`: appends `VarInt len + payload` to `dst`.
pub fn write_frame(payload: &[u8], dst: &mut BytesMut) -> Result<(), ProtocolError> {
    let len = payload.len();
    if len > MAX_FRAME_PAYLOAD {
        return Err(ProtocolError::FrameTooLarge(len));
    }
    // Checked above: at most 2^21 - 1, so the cast is lossless.
    let len_i32 = len as i32;
    dst.reserve(var_int_size(len_i32) + len);
    dst.put_var_int(len_i32);
    dst.put_slice(payload);
    Ok(())
}

/// `MessageDeserializer.decode`: decodes one frame payload in `state`.
///
/// Returns `Ok(None)` for an empty frame (vanilla ignores it). Unknown ids are
/// `"Bad packet id N"`, and bytes left unread after the packet body are
/// `"Packet was larger than I expected, …"`.
pub fn decode_packet<P: PacketSet>(
    state: ConnectionState,
    frame: Bytes,
) -> Result<Option<P>, ProtocolError> {
    if frame.is_empty() {
        return Ok(None);
    }
    let mut reader = PacketReader::new(frame);
    let id = reader.read_var_int()?;
    let packet = P::decode(state, id, &mut reader)?;
    if reader.remaining() > 0 {
        return Err(ProtocolError::TrailingBytes {
            extra: reader.remaining(),
            id,
        });
    }
    Ok(Some(packet))
}

/// Splits and decodes the next non-empty frame from `src`.
///
/// Returns `Ok(None)` when `src` holds no complete non-empty frame yet.
/// Call it in a loop and apply state transitions (`C00Handshake`, login
/// success) between calls, as vanilla does on the network thread.
pub fn decode_frame<P: PacketSet>(
    state: ConnectionState,
    src: &mut BytesMut,
) -> Result<Option<P>, ProtocolError> {
    while let Some(frame) = split_frame(src)? {
        if let Some(packet) = decode_packet(state, frame)? {
            return Ok(Some(packet));
        }
    }
    Ok(None)
}

/// `MessageSerializer` + `MessageSerializer2`: encodes `packet` and appends
/// the framed bytes to `dst`.
///
/// `scratch` is a reusable buffer for the unframed payload; it is cleared on
/// entry. A packet that does not belong to `state` is rejected with
/// `"Can't serialize unregistered packet"`.
pub fn encode_packet<P: PacketSet>(
    state: ConnectionState,
    packet: &P,
    scratch: &mut BytesMut,
    dst: &mut BytesMut,
) -> Result<(), ProtocolError> {
    if packet.state() != state {
        return Err(ProtocolError::UnregisteredPacket);
    }
    scratch.clear();
    scratch.put_var_int(packet.id());
    packet.encode_body(scratch)?;
    write_frame(scratch, dst)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_complete_frames_only() {
        let mut src = BytesMut::from(&[0x03, 1, 2][..]);
        assert_eq!(split_frame(&mut src).unwrap(), None);
        assert_eq!(src.len(), 3, "incomplete frame leaves the buffer untouched");
        src.extend_from_slice(&[3, 0x00, 0x01, 9]);
        assert_eq!(split_frame(&mut src).unwrap().unwrap().as_ref(), &[1, 2, 3]);
        assert_eq!(
            split_frame(&mut src).unwrap().unwrap().as_ref(),
            &[] as &[u8]
        );
        assert_eq!(split_frame(&mut src).unwrap().unwrap().as_ref(), &[9]);
        assert!(src.is_empty());
    }

    #[test]
    fn partial_header_waits() {
        let mut src = BytesMut::from(&[0x80, 0x80][..]);
        assert_eq!(split_frame(&mut src).unwrap(), None);
        assert_eq!(src.len(), 2);
    }

    #[test]
    fn rejects_four_byte_header() {
        let mut src = BytesMut::from(&[0x80, 0x80, 0x80, 0x01][..]);
        assert_eq!(
            split_frame(&mut src).unwrap_err().to_string(),
            "length wider than 21-bit"
        );
    }

    #[test]
    fn prepender_limits() {
        let mut dst = BytesMut::new();
        write_frame(&vec![0; MAX_FRAME_PAYLOAD], &mut dst).unwrap();
        assert_eq!(&dst[..3], &[0xFF, 0xFF, 0x7F]);
        assert_eq!(dst.len(), 3 + MAX_FRAME_PAYLOAD);
        let err = write_frame(&vec![0; MAX_FRAME_PAYLOAD + 1], &mut dst).unwrap_err();
        assert_eq!(err.to_string(), "unable to fit 2097152 into 3");
    }

    #[test]
    fn non_minimal_header_is_accepted() {
        // Vanilla decodes the header with readVarInt, so padded encodings work.
        let mut src = BytesMut::from(&[0x81, 0x80, 0x00, 7][..]);
        assert_eq!(split_frame(&mut src).unwrap().unwrap().as_ref(), &[7]);
    }
}
