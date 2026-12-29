//! Incremental Server-Sent Events parser (text/event-stream).
//!
//! Rules implemented (WHATWG SSE subset used by MCP Streamable HTTP):
//! - events are separated by a blank line; `\n`, `\r\n` and `\r` line endings are accepted;
//! - `:` lines are comments;
//! - `data:` lines are concatenated with `\n`; empty data events are dropped ("priming" events);
//! - `event:` and `id:` fields are captured, `retry:` is ignored.

use crate::HostError;

/// One dispatched SSE event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: Option<String>,
    pub id: Option<String>,
}

/// Stateful SSE parser. Feed raw response bytes with [`SseParser::push`].
#[derive(Debug)]
pub struct SseParser {
    max_event_size: usize,
    line: Vec<u8>,
    data: Vec<u8>,
    event: Option<String>,
    id: Option<String>,
    /// A pending `\r` was seen at the end of the previous chunk (CRLF split across chunks).
    pending_cr: bool,
}

impl SseParser {
    pub fn new(max_event_size: usize) -> Self {
        Self {
            max_event_size,
            line: Vec::new(),
            data: Vec::new(),
            event: None,
            id: None,
            pending_cr: false,
        }
    }

    /// Feed a chunk of raw bytes; returns all events completed by this chunk.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Vec<SseEvent>, HostError> {
        let mut events = Vec::new();
        for &byte in chunk {
            if self.pending_cr {
                self.pending_cr = false;
                if byte == b'\n' {
                    continue; // swallow LF after CR
                }
            }
            if byte == b'\r' {
                self.pending_cr = true;
                self.process_line(&mut events)?;
                continue;
            }
            if byte == b'\n' {
                self.process_line(&mut events)?;
                continue;
            }
            if self.line.len() >= self.max_event_size {
                return Err(HostError::response_too_large(self.max_event_size));
            }
            self.line.push(byte);
        }
        Ok(events)
    }

    /// Flush any trailing event at EOF (an event without a final blank line).
    pub fn finish(&mut self) -> Result<Vec<SseEvent>, HostError> {
        let mut events = Vec::new();
        if !self.line.is_empty() {
            self.process_line(&mut events)?;
        }
        self.dispatch(&mut events);
        Ok(events)
    }

    fn process_line(&mut self, events: &mut Vec<SseEvent>) -> Result<(), HostError> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            self.dispatch(events);
            return Ok(());
        }
        if line[0] == b':' {
            return Ok(()); // comment
        }
        let text = String::from_utf8_lossy(&line);
        let (field, value) = match text.find(':') {
            Some(idx) => {
                let (name, rest) = text.split_at(idx);
                let value = rest[1..].strip_prefix(' ').unwrap_or(&rest[1..]);
                (name, value)
            }
            None => (text.as_ref(), ""),
        };
        match field {
            "data" => {
                let extra = value.len() + usize::from(!self.data.is_empty());
                if self.data.len() + extra > self.max_event_size {
                    return Err(HostError::response_too_large(self.max_event_size));
                }
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data.extend_from_slice(value.as_bytes());
            }
            "event" => self.event = Some(value.to_string()),
            "id" => self.id = Some(value.to_string()),
            _ => {}
        }
        Ok(())
    }

    fn dispatch(&mut self, events: &mut Vec<SseEvent>) {
        if !self.data.is_empty() {
            let data = String::from_utf8_lossy(&self.data).into_owned();
            events.push(SseEvent {
                event: self.event.take(),
                data: Some(data),
                id: self.id.take(),
            });
        } else {
            self.event = None;
            self.id = None;
        }
        self.data.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_all(parser: &mut SseParser, chunks: &[&[u8]]) -> Vec<SseEvent> {
        let mut out = Vec::new();
        for c in chunks {
            out.extend(parser.push(c).unwrap());
        }
        out.extend(parser.finish().unwrap());
        out
    }

    #[test]
    fn skips_priming_empty_event_and_parses_json_data() {
        let mut p = SseParser::new(1024);
        let events = push_all(
            &mut p,
            &[b"event: message\ndata:\n\nid: 1\nevent: message\ndata: {\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}\n\n"],
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event.as_deref(), Some("message"));
        assert_eq!(
            events[0].data.as_deref(),
            Some("{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{}}")
        );
        assert_eq!(events[0].id.as_deref(), Some("1"));
    }

    #[test]
    fn joins_multiline_data_and_ignores_comments_and_retry() {
        let mut p = SseParser::new(1024);
        let events = push_all(
            &mut p,
            &[b": keep-alive\r\nretry: 1000\r\ndata: line1\r\ndata: line2\r\n\r\n"],
        );
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data.as_deref(), Some("line1\nline2"));
    }

    #[test]
    fn handles_chunk_boundaries_and_split_crlf() {
        let mut p = SseParser::new(1024);
        let events = push_all(
            &mut p,
            &[b"data: {\"a\":", b"1}\r", b"\n\r", b"\ndata: second\n\n"],
        );
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].data.as_deref(), Some("{\"a\":1}"));
        assert_eq!(events[1].data.as_deref(), Some("second"));
    }

    #[test]
    fn flushes_trailing_event_without_blank_line() {
        let mut p = SseParser::new(1024);
        let events = push_all(&mut p, &[b"data: tail"]);
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data.as_deref(), Some("tail"));
    }

    #[test]
    fn rejects_oversized_line() {
        let mut p = SseParser::new(8);
        let err = p.push(b"data: 123456789\n\n").unwrap_err();
        assert_eq!(err.code, "response_too_large");
    }

    #[test]
    fn rejects_accumulated_multiline_data_over_limit() {
        let mut p = SseParser::new(16);
        // 每行长度都 ≤ 16，但两行 data 拼接后超过 16 → 报错而非静默丢弃事件
        let err = p.push(b"data: 12345678\ndata: 87654321\n").unwrap_err();
        assert_eq!(err.code, "response_too_large");
    }
}
