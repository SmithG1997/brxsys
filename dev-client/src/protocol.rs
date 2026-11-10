//! Tunnel protocol messages. Keep in sync with `system/backend/src/tunnels/mod.rs`, which documents
//! the protocol.

use bytes::{BufMut, Bytes, BytesMut};
use serde::{Deserialize, Serialize};
use tokio_tungstenite::tungstenite::Message;

/// The protocol's version. Version 2 added flow control.
pub const PROTOCOL: u32 = 2;

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Control {
    Hello {
        protocol: u32,
        manifest: serde_json::Value,
        /// The file at the manifest's `icon`, base64. Without it the system shows a default icon.
        #[serde(skip_serializing_if = "Option::is_none")]
        icon: Option<String>,
    },
    Ready {
        /// Missing from systems older than version 2.
        #[serde(default)]
        protocol: u32,
        name: String,
        path: String,
    },
    Rejected {
        message: String,
    },
    /// Another dev client connected with the same name and took the tunnel over.
    Replaced,
    Request {
        id: u32,
        method: String,
        /// Path and query as the app sees it.
        uri: String,
        headers: Vec<(String, String)>,
        /// Whether body frames follow. False for bodiless requests and upgrades.
        body: bool,
    },
    Response {
        id: u32,
        status: u16,
        headers: Vec<(String, String)>,
    },
    End {
        id: u32,
    },
    Error {
        id: u32,
        message: String,
    },
    Cancel {
        id: u32,
    },
    /// The sender's consumer took `bytes` of the exchange's data: that much more may be sent.
    Window {
        id: u32,
        bytes: u32,
    },
}

impl Control {
    pub fn message(&self) -> Message {
        Message::Text(
            serde_json::to_string(self)
                .expect("control messages serialize")
                .into(),
        )
    }
}

/// A body chunk: the request id as 4 big-endian bytes, then the data.
pub fn data_frame(id: u32, data: &[u8]) -> Message {
    let mut frame = BytesMut::with_capacity(4 + data.len());
    frame.put_u32(id);
    frame.put_slice(data);
    Message::Binary(frame.freeze())
}

pub fn parse_data_frame(frame: &Bytes) -> Option<(u32, Bytes)> {
    let id = u32::from_be_bytes(frame.get(..4)?.try_into().ok()?);
    Some((id, frame.slice(4..)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_frames_round_trip() {
        let Message::Binary(frame) = data_frame(258, b"hi") else {
            panic!("not binary");
        };
        assert_eq!(&frame[..], &[0, 0, 1, 2, b'h', b'i']);
        assert_eq!(
            parse_data_frame(&frame),
            Some((258, Bytes::from_static(b"hi")))
        );
        assert_eq!(parse_data_frame(&Bytes::from_static(b"ab")), None);
    }

    #[test]
    fn parses_requests() {
        let json = r#"{"type":"request","id":7,"method":"GET","uri":"/a?b","headers":[["host","localhost"]],"body":false}"#;
        let Ok(Control::Request { id, uri, body, .. }) = serde_json::from_str(json) else {
            panic!("not a request");
        };
        assert_eq!((id, uri.as_str(), body), (7, "/a?b", false));
    }
}
