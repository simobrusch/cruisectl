//! Messages on the wire: the length as four bytes, high byte first, then JSON.

use std::io;

use serde::{Serialize, de::DeserializeOwned};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// No message may be longer than this many bytes.
pub const MAX_FRAME: usize = 16 * 1024 * 1024;

/// The texts leave out what the message was, since they can end up in a log.
#[derive(Debug, thiserror::Error)]
pub enum FrameError {
    #[error("the connection broke: {}", .0.kind())]
    Io(#[from] io::Error),
    #[error("a message of {0} bytes is too long")]
    TooLong(usize),
    #[error("a message could not be understood")]
    Broken,
}

/// Reads one message, or `None` once the other side has closed the connection.
/// Not cancel-safe: dropping it can lose half a message.
pub async fn read_frame<T: DeserializeOwned>(
    reader: &mut (impl AsyncRead + Unpin),
) -> Result<Option<T>, FrameError> {
    let length = match reader.read_u32().await {
        Ok(length) => usize::try_from(length).unwrap_or(usize::MAX),
        Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if length > MAX_FRAME {
        return Err(FrameError::TooLong(length));
    }
    // Grows with what really arrives, not with what the length claims.
    let mut json = Vec::new();
    let mut body = reader.take(length as u64);
    if body.read_to_end(&mut json).await? < length {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    serde_json::from_slice(&json)
        .map(Some)
        .map_err(|_| FrameError::Broken)
}

/// Writes one message. Nothing is written if it is too long.
pub async fn write_frame(
    writer: &mut (impl AsyncWrite + Unpin),
    message: &impl Serialize,
) -> Result<(), FrameError> {
    let json = serde_json::to_vec(message).map_err(|_| FrameError::Broken)?;
    if json.len() > MAX_FRAME {
        return Err(FrameError::TooLong(json.len()));
    }
    let length = u32::try_from(json.len()).map_err(|_| FrameError::TooLong(json.len()))?;
    let frame = [&length.to_be_bytes(), json.as_slice()].concat();
    writer.write_all(&frame).await?;
    Ok(writer.flush().await?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::ToEngine;

    async fn read(mut bytes: &[u8]) -> Result<Option<ToEngine>, FrameError> {
        read_frame(&mut bytes).await
    }

    fn framed(json: &str) -> Vec<u8> {
        let length = u32::try_from(json.len()).expect("short");
        [&length.to_be_bytes(), json.as_bytes()].concat()
    }

    #[tokio::test]
    async fn messages_arrive_one_by_one() {
        let messages = [ToEngine::Hello { protocol: 1 }, ToEngine::Shutdown];
        let mut wire = Vec::new();
        for message in &messages {
            write_frame(&mut wire, message).await.expect("should write");
        }

        let mut rest = wire.as_slice();
        for message in messages {
            let read = read_frame(&mut rest).await.expect("should read");
            assert_eq!(read, Some(message));
        }
        let end = read_frame::<ToEngine>(&mut rest).await.expect("the end");
        assert_eq!(end, None);
    }

    #[tokio::test]
    async fn the_length_comes_first_as_four_bytes() {
        let mut wire = Vec::new();

        write_frame(&mut wire, &ToEngine::Sync)
            .await
            .expect("should write");

        assert_eq!(wire, framed(r#""Sync""#));
    }

    #[tokio::test]
    async fn a_length_over_the_limit_is_refused_without_reading_on() {
        let length = u32::try_from(MAX_FRAME + 1).expect("fits");
        let mut wire: &[u8] = &[&length.to_be_bytes()[..], b"rest"].concat();

        let error = read_frame::<ToEngine>(&mut wire).await.expect_err("fails");

        assert!(matches!(error, FrameError::TooLong(n) if n == MAX_FRAME + 1));
        assert_eq!(wire, b"rest");
    }

    #[tokio::test]
    async fn a_message_over_the_limit_is_not_written() {
        let mut wire = Vec::new();

        let error = write_frame(&mut wire, &"x".repeat(MAX_FRAME))
            .await
            .expect_err("fails");

        assert!(matches!(error, FrameError::TooLong(_)));
        assert!(wire.is_empty());
    }

    #[tokio::test]
    async fn half_a_message_is_an_error() {
        let whole = framed(r#""Sync""#);

        let error = read(&whole[..whole.len() - 1]).await.expect_err("fails");

        assert!(matches!(error, FrameError::Io(_)), "{error}");
    }

    #[tokio::test]
    async fn an_unknown_message_is_an_error_that_does_not_repeat_it() {
        for json in [r#""my-secret""#, "my-secret", ""] {
            let error = read(&framed(json)).await.expect_err("fails");

            assert_eq!(error.to_string(), "a message could not be understood");
        }
    }
}
