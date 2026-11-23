//! Native-messaging framing.
//!
//! Firefox native messaging is a byte stream of `u32` little-endian length followed by that many
//! bytes of UTF-8 JSON. Nothing except frames may be written to the same stream.

use std::io::{Read, Write};

/// Firefox's limit for a message from the host to the extension.
pub const MAX_OUTBOUND: usize = 1024 * 1024;
/// Limit OpenPly accepts from the extension (Firefox allows up to 4 GB; we refuse more than 64 MB).
pub const MAX_INBOUND: usize = 64 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("message of {0} bytes exceeds the limit")]
    TooLarge(usize),
    #[error("invalid JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// Read one message. `Ok(None)` on clean EOF (the extension disconnected).
///
/// A stream that ends inside a header or a payload is an error, not a clean EOF: the frame
/// boundary is lost and nothing after it can be trusted.
pub fn read_message(reader: &mut impl Read) -> Result<Option<serde_json::Value>, FrameError> {
    let mut header = [0u8; 4];
    if !read_exact_or_eof(reader, &mut header)? {
        return Ok(None);
    }
    let length = u32::from_le_bytes(header) as usize;
    if length > MAX_INBOUND {
        return Err(FrameError::TooLarge(length));
    }
    let mut payload = vec![0u8; length];
    if !read_exact_or_eof(reader, &mut payload)? {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
    }
    Ok(Some(serde_json::from_slice(&payload)?))
}

/// Write one message; errors with TooLarge instead of sending a frame Firefox would drop.
pub fn write_message(writer: &mut impl Write, value: &serde_json::Value) -> Result<(), FrameError> {
    let bytes = encode_frame(value)?;
    writer.write_all(&bytes)?;
    // Native messaging has no message delimiter: the browser only forwards what is flushed.
    writer.flush()?;
    Ok(())
}

/// The exact bytes [`write_message`] would write. Shared by the transcript tests and the
/// byte-level fixtures in `spec/link`.
pub fn encode_frame(value: &serde_json::Value) -> Result<Vec<u8>, FrameError> {
    let payload = serde_json::to_vec(value)?;
    if payload.len() > MAX_OUTBOUND {
        return Err(FrameError::TooLarge(payload.len()));
    }
    let mut frame = Vec::with_capacity(4 + payload.len());
    frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    frame.extend_from_slice(&payload);
    Ok(frame)
}

/// Fill `buffer` from `reader`. `Ok(false)` only when EOF came before the first byte (a clean
/// disconnect); a shorter read is `UnexpectedEof`.
fn read_exact_or_eof(reader: &mut impl Read, buffer: &mut [u8]) -> std::io::Result<bool> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(false);
                }
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof));
            }
            Ok(n) => filled += n,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A reader that hands out at most `chunk` bytes per call, to prove framing does not depend on
    /// how the pipe splits the stream.
    struct Trickle<'a> {
        data: &'a [u8],
        chunk: usize,
    }

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if self.data.is_empty() {
                return Ok(0);
            }
            let take = self.chunk.min(buf.len()).min(self.data.len());
            buf[..take].copy_from_slice(&self.data[..take]);
            self.data = &self.data[take..];
            Ok(take)
        }
    }

    fn framed(value: &serde_json::Value) -> Vec<u8> {
        encode_frame(value).expect("frame")
    }

    #[test]
    fn raw_frame_bytes_match_the_wire_format() {
        let bytes = framed(&json!({"type":"ping"}));
        assert_eq!(&bytes[..4], &[15, 0, 0, 0]);
        assert_eq!(&bytes[4..], br#"{"type":"ping"}"#);
    }

    #[test]
    fn round_trips_a_message() {
        let value = json!({"type":"hello","protocolVersion":2,"nested":{"list":[1,2,3]}});
        let wire = framed(&value);
        let decoded = read_message(&mut wire.as_slice()).unwrap().unwrap();
        assert_eq!(decoded, value);
    }

    #[test]
    fn round_trips_through_write_message() {
        let value = json!({"type":"done","requestId":"a","bestMove":null});
        let mut out = Vec::new();
        write_message(&mut out, &value).unwrap();
        assert_eq!(out, framed(&value));
        assert_eq!(read_message(&mut out.as_slice()).unwrap().unwrap(), value);
    }

    #[test]
    fn writes_utf8_without_escaping_non_ascii() {
        let value = json!({"san":"Øé♞"});
        let bytes = framed(&value);
        let text = std::str::from_utf8(&bytes[4..]).unwrap();
        assert!(text.contains('Ø'), "expected literal UTF-8, got {text}");
        assert_eq!(
            u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize,
            bytes.len() - 4
        );
    }

    #[test]
    fn clean_eof_returns_none() {
        let mut empty: &[u8] = &[];
        assert!(read_message(&mut empty).unwrap().is_none());
    }

    #[test]
    fn reads_two_messages_and_then_eof() {
        let mut wire = framed(&json!({"type":"ping"}));
        wire.extend(framed(&json!({"type":"pong"})));
        let mut reader = wire.as_slice();
        assert_eq!(read_message(&mut reader).unwrap().unwrap()["type"], "ping");
        assert_eq!(read_message(&mut reader).unwrap().unwrap()["type"], "pong");
        assert!(read_message(&mut reader).unwrap().is_none());
    }

    #[test]
    fn partial_header_at_eof_is_an_error() {
        for missing in 1..4 {
            let full = framed(&json!({"type":"ping"}));
            let wire = full[..4 - missing].to_vec();
            let error = read_message(&mut wire.as_slice()).unwrap_err();
            assert!(
                matches!(error, FrameError::Io(_)),
                "missing {missing}: {error:?}"
            );
        }
    }

    #[test]
    fn truncated_payload_is_an_error() {
        let full = framed(&json!({"type":"analyze","fen":"8/8/8/8/8/8/8/8 w - - 0 1"}));
        let wire = full[..full.len() - 3].to_vec();
        let error = read_message(&mut wire.as_slice()).unwrap_err();
        assert!(matches!(error, FrameError::Io(_)), "{error:?}");
    }

    #[test]
    fn reads_across_a_trickling_stream() {
        let full = framed(&json!({"type":"update","depth":42,"pvs":[{"move":"e2e4","cp":30}]}));
        for chunk in [1usize, 2, 3, 7] {
            let mut reader = Trickle { data: &full, chunk };
            let value = read_message(&mut reader).unwrap().unwrap();
            assert_eq!(value["depth"], 42, "chunk {chunk}");
        }
    }

    #[test]
    fn oversize_header_is_refused_before_allocating() {
        let wire = ((MAX_INBOUND as u32) + 1).to_le_bytes().to_vec();
        let error = read_message(&mut wire.as_slice()).unwrap_err();
        assert!(
            matches!(error, FrameError::TooLarge(n) if n == MAX_INBOUND + 1),
            "{error:?}"
        );
    }

    #[test]
    fn a_header_claiming_more_than_the_stream_holds_is_an_error() {
        let mut wire = 100u32.to_le_bytes().to_vec();
        wire.extend_from_slice(br#"{"type":"ping"}"#);
        let error = read_message(&mut wire.as_slice()).unwrap_err();
        assert!(matches!(error, FrameError::Io(_)), "{error:?}");
    }

    #[test]
    fn invalid_json_is_reported_as_json_not_io() {
        let payload = b"{not json";
        let mut wire = (payload.len() as u32).to_le_bytes().to_vec();
        wire.extend_from_slice(payload);
        let error = read_message(&mut wire.as_slice()).unwrap_err();
        assert!(matches!(error, FrameError::Json(_)), "{error:?}");
    }

    #[test]
    fn empty_payload_is_invalid_json() {
        let wire = 0u32.to_le_bytes().to_vec();
        let error = read_message(&mut wire.as_slice()).unwrap_err();
        assert!(matches!(error, FrameError::Json(_)), "{error:?}");
    }

    #[test]
    fn oversized_outbound_message_is_refused() {
        let big = "x".repeat(MAX_OUTBOUND);
        let value = json!({ "text": big });
        let error = write_message(&mut Vec::new(), &value).unwrap_err();
        assert!(matches!(error, FrameError::TooLarge(_)), "{error:?}");
    }

    #[test]
    fn message_at_the_outbound_limit_is_accepted() {
        // `{"a":""}` adds exactly 8 bytes of JSON around the payload.
        let filler = "x".repeat(MAX_OUTBOUND - 8);
        let value = json!({ "a": filler });
        let bytes = encode_frame(&value).unwrap();
        assert_eq!(bytes.len(), 4 + MAX_OUTBOUND);
    }
}
