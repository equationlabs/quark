//! Pure JSON-RPC 2.0 `Content-Length` framing codec for stdio LSP transport.

use std::io::BufRead;

use serde_json::Value;

use crate::error::LspError;

/// Upper bound on a single LSP message body (16 MiB) to guard against corrupted frames.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024 * 1024;

/// Encodes a JSON-RPC payload with its `Content-Length` header.
pub fn encode_message(payload: &Value) -> Result<Vec<u8>, LspError> {
    let body = serde_json::to_vec(payload)
        .map_err(|err| LspError::Protocol(format!("failed to serialize message: {err}")))?;
    if body.len() > MAX_MESSAGE_BYTES {
        return Err(LspError::Protocol(format!(
            "outbound message exceeds {MAX_MESSAGE_BYTES} bytes"
        )));
    }
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut framed = Vec::with_capacity(header.len() + body.len());
    framed.extend_from_slice(header.as_bytes());
    framed.extend_from_slice(&body);
    Ok(framed)
}

/// Reads a single `Content-Length`-framed JSON-RPC message from `reader`.
///
/// Returns `Ok(None)` on clean EOF before any header bytes are read.
pub fn read_message<R: BufRead>(reader: &mut R) -> Result<Option<Value>, LspError> {
    let mut content_length: Option<usize> = None;
    let mut line = String::new();
    let mut saw_any_header = false;

    loop {
        line.clear();
        let bytes_read = reader
            .read_line(&mut line)
            .map_err(|err| LspError::Io(err.to_string()))?;

        if bytes_read == 0 {
            if !saw_any_header {
                return Ok(None);
            }
            return Err(LspError::ServerExited);
        }

        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            if !saw_any_header {
                continue;
            }
            break;
        }

        saw_any_header = true;
        if let Some((name, value)) = trimmed.split_once(':')
            && name.trim().eq_ignore_ascii_case("content-length")
        {
            let parsed = value
                .trim()
                .parse::<usize>()
                .map_err(|_| LspError::Protocol(format!("invalid Content-Length: {value}")))?;
            if parsed > MAX_MESSAGE_BYTES {
                return Err(LspError::Protocol(format!(
                    "Content-Length {parsed} exceeds limit of {MAX_MESSAGE_BYTES} bytes"
                )));
            }
            content_length = Some(parsed);
        }
    }

    let length = content_length
        .ok_or_else(|| LspError::Protocol("missing Content-Length header".to_owned()))?;
    let mut body = vec![0u8; length];
    reader
        .read_exact(&mut body)
        .map_err(|err| LspError::Io(err.to_string()))?;

    let value: Value = serde_json::from_slice(&body)
        .map_err(|err| LspError::Protocol(format!("invalid JSON body: {err}")))?;
    Ok(Some(value))
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use serde_json::json;

    use super::{MAX_MESSAGE_BYTES, encode_message, read_message};

    #[test]
    fn round_trips_multibyte_utf8_payload() {
        let payload = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": { "text": "héllo 日本語 🚀" }
        });
        let bytes = encode_message(&payload).expect("encode");
        let mut reader = Cursor::new(bytes);
        let decoded = read_message(&mut reader).expect("read").expect("some");
        assert_eq!(decoded, payload);
        assert_eq!(read_message(&mut reader).expect("eof"), None);
    }

    #[test]
    fn parses_lowercase_headers_and_extra_fields() {
        let body = r#"{"jsonrpc":"2.0","method":"exit"}"#;
        let raw = format!(
            "content-type: application/vscode-jsonrpc; charset=utf-8\r\ncontent-length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let mut reader = Cursor::new(raw.into_bytes());
        let decoded = read_message(&mut reader).expect("read").expect("some");
        assert_eq!(decoded["method"], "exit");
    }

    #[test]
    fn rejects_oversized_content_length() {
        let raw = format!("Content-Length: {}\r\n\r\n", MAX_MESSAGE_BYTES + 1);
        let mut reader = Cursor::new(raw.into_bytes());
        assert!(read_message(&mut reader).is_err());
    }

    #[test]
    fn rejects_missing_content_length() {
        let raw = b"Content-Type: application/json\r\n\r\n{}";
        let mut reader = Cursor::new(&raw[..]);
        assert!(read_message(&mut reader).is_err());
    }
}
