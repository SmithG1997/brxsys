//! The answer stream's server-sent events: `event: <type>` and `data: <the event as JSON>`, so the
//! data alone says what it is. Comments (`: ...`) are keep-alives.

use crate::Event;

/// One event, ready to write to the stream.
pub fn encode(event: &Event) -> String {
    let data = serde_json::to_string(event).expect("events serialize");
    format!("event: {}\ndata: {data}\n\n", event.name())
}

/// Reads events out of a byte stream as it arrives, in any chunks.
#[derive(Default)]
pub struct Decoder {
    buffer: String,
    /// The end of the last chunk when it stopped inside a UTF-8 sequence.
    partial: Vec<u8>,
}

impl Decoder {
    pub fn push(&mut self, chunk: &[u8]) {
        self.partial.extend_from_slice(chunk);
        let valid = match std::str::from_utf8(&self.partial) {
            Ok(text) => text.len(),
            Err(err) => err.valid_up_to(),
        };
        let text = std::str::from_utf8(&self.partial[..valid]).expect("checked");
        self.buffer.push_str(&text.replace("\r\n", "\n"));
        self.partial.drain(..valid);
    }

    /// The next complete event, if one has arrived. Blocks without data, or with data that isn't
    /// an event, are skipped.
    pub fn next_event(&mut self) -> Option<Event> {
        loop {
            let end = self.buffer.find("\n\n")?;
            let block: String = self.buffer.drain(..end + 2).collect();
            let data: Vec<&str> = block
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|data| data.strip_prefix(' ').unwrap_or(data))
                .collect();
            if let Ok(event) = serde_json::from_str(&data.join("\n")) {
                return Some(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StopReason;

    #[test]
    fn round_trips_across_chunks() {
        let text = encode(&Event::Text { text: "hé".into() });
        let stop = encode(&Event::Stop {
            reason: StopReason::EndTurn,
        });
        let stream = format!(": keep-alive\n\n{text}{}", stop.replace('\n', "\r\n"));
        let bytes = stream.as_bytes();
        // Split inside the é.
        let split = stream.find('é').unwrap() + 1;

        let mut decoder = Decoder::default();
        decoder.push(&bytes[..split]);
        assert_eq!(decoder.next_event(), None);
        decoder.push(&bytes[split..]);
        assert_eq!(
            decoder.next_event(),
            Some(Event::Text { text: "hé".into() })
        );
        assert_eq!(
            decoder.next_event(),
            Some(Event::Stop {
                reason: StopReason::EndTurn
            })
        );
        assert_eq!(decoder.next_event(), None);
    }
}
