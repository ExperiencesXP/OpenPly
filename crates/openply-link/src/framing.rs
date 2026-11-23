//! Native-messaging framing.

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
pub fn read_message(reader: &mut impl Read) -> Result<Option<serde_json::Value>, FrameError> {
    let _ = reader;
    unimplemented!("lane L")
}

/// Write one message; errors with TooLarge instead of sending a frame Firefox would drop.
pub fn write_message(writer: &mut impl Write, value: &serde_json::Value) -> Result<(), FrameError> {
    let _ = (writer, value);
    unimplemented!("lane L")
}
