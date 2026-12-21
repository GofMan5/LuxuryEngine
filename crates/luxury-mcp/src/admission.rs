//! Raw-frame admission in front of the SDK stdio transport.
//!
//! The SDK parses lines into typed JSON and keeps the session alive after an
//! oversized line; SPEC §8 requires size, depth and duplicate-key checks
//! *before* a JSON value exists and session termination on a violation.
//! `AdmittedReader` wraps stdin: each newline-delimited frame is checked with
//! bounded buffering, then handed to the SDK unchanged. A violation ends the
//! stream (EOF for the SDK), so the service loop performs its normal shutdown,
//! including dropping the project owner. stdout is never touched here.
use std::{
    borrow::Cow,
    collections::BTreeSet,
    io,
    pin::Pin,
    task::{Context, Poll},
};

/// Inclusive wire-byte ceiling: the LF delimiter is part of the frame.
pub(crate) const MAX_REQUEST_BYTES: usize = 262_144;
pub(crate) const MAX_JSON_DEPTH: usize = 32;

/// Static, path-free reason suitable for the stderr diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Violation {
    TooLarge,
    TooDeep,
    DuplicateKey,
}

impl Violation {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::TooLarge => "request_bytes",
            Self::TooDeep => "json_depth",
            Self::DuplicateKey => "duplicate_key",
        }
    }
}

/// Structural checks on raw bytes. JSON grammar and numbers are left to the
/// SDK parser; this only decides whether the frame may reach it.
pub(crate) fn check(line: &[u8]) -> Option<Violation> {
    let text = std::str::from_utf8(line).ok()?;
    // An array has no key set. For an object, deterministic ordered lookup
    // bounds comparisons per key without scanning all preceding members.
    let mut stack: Vec<Option<BTreeSet<Cow<'_, str>>>> = Vec::with_capacity(MAX_JSON_DEPTH);
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'{' | b'[' => {
                if stack.len() == MAX_JSON_DEPTH {
                    return Some(Violation::TooDeep);
                }
                stack.push((bytes[index] == b'{').then(BTreeSet::new));
                index += 1;
            }
            b'}' | b']' => {
                let _ = stack.pop();
                index += 1;
            }
            b'"' => {
                let end = scan_string(bytes, index)?;
                if let Some(Some(current)) = stack.last_mut()
                    && skip_ws(bytes, end).is_some_and(|i| bytes[i] == b':')
                {
                    let raw = &text[index..end];
                    // Use the existing JSON decoder for escapes (including
                    // surrogate pairs); leave malformed strings to the SDK.
                    // Equality is exact after unescaping, not normalization.
                    let key = if raw.contains('\\') {
                        serde_json::from_str::<String>(raw).ok().map(Cow::Owned)
                    } else {
                        Some(Cow::Borrowed(&raw[1..raw.len() - 1]))
                    };
                    if let Some(key) = key
                        && !current.insert(key)
                    {
                        return Some(Violation::DuplicateKey);
                    }
                }
                index = end;
            }
            _ => index += 1,
        }
    }
    None
}

/// Finds the byte after the closing quote, or `None` for an unterminated string.
fn scan_string(bytes: &[u8], start: usize) -> Option<usize> {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'"' => return Some(i + 1),
            _ => i += 1,
        }
    }
    None
}

fn skip_ws(bytes: &[u8], mut i: usize) -> Option<usize> {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    (i < bytes.len()).then_some(i)
}

/// Reader that admits one frame at a time with one capped frame buffer and a
/// fixed-size chunk for raw input (which may include parts of several frames).
pub(crate) struct AdmittedReader<R> {
    inner: R,
    chunk: Vec<u8>,
    chunk_len: usize,
    chunk_pos: usize,
    frame: Vec<u8>,
    /// Output offset when `frame` is admitted, otherwise still collecting.
    pending_pos: Option<usize>,
    /// Last violation, for the caller's diagnostic; the stream then reports EOF.
    pub(crate) violation: Option<Violation>,
    finished: bool,
}

impl<R> AdmittedReader<R> {
    pub(crate) fn new(inner: R) -> Self {
        Self {
            inner,
            chunk: vec![0; 16 * 1024],
            chunk_len: 0,
            chunk_pos: 0,
            frame: Vec::with_capacity(MAX_REQUEST_BYTES),
            pending_pos: None,
            violation: None,
            finished: false,
        }
    }
}

impl<R: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for AdmittedReader<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        loop {
            if this.finished || buf.remaining() == 0 {
                return Poll::Ready(Ok(()));
            }
            if let Some(pos) = this.pending_pos {
                let n = buf.remaining().min(this.frame.len() - pos);
                let end = pos + n;
                buf.put_slice(&this.frame[pos..end]);
                this.pending_pos = (end < this.frame.len()).then_some(end);
                if this.pending_pos.is_none() {
                    this.frame.clear();
                }
                return Poll::Ready(Ok(()));
            }
            // Do not read another raw chunk until the current one is consumed.
            if this.chunk_pos == this.chunk_len {
                let mut raw = tokio::io::ReadBuf::new(&mut this.chunk);
                std::task::ready!(Pin::new(&mut this.inner).poll_read(cx, &mut raw))?;
                this.chunk_len = raw.filled().len();
                this.chunk_pos = 0;
                if this.chunk_len == 0 {
                    // A trailing partial line below the cap is not a frame.
                    this.finished = true;
                    return Poll::Ready(Ok(()));
                }
            }
            let data = &this.chunk[this.chunk_pos..this.chunk_len];
            let remaining = MAX_REQUEST_BYTES - this.frame.len();
            let allowed = &data[..data.len().min(remaining)];
            let violation = if let Some(end) = allowed.iter().position(|&b| b == b'\n') {
                this.frame.extend_from_slice(&allowed[..=end]);
                this.chunk_pos += end + 1;
                if let Some(violation) = check(&this.frame) {
                    violation
                } else {
                    this.pending_pos = Some(0);
                    continue;
                }
            } else if allowed.len() == remaining {
                // No room for the mandatory LF, even if it arrives next.
                Violation::TooLarge
            } else {
                this.frame.extend_from_slice(allowed);
                this.chunk_pos += allowed.len();
                continue;
            };
            this.violation = Some(violation);
            this.finished = true;
            return Poll::Ready(Ok(()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn admits_bounded_frames_and_rejects_structural_violations() {
        assert_eq!(check(br#"{"a":[1,2,{"b":"}"}]}"#), None);
        assert_eq!(check(b"[]"), None);
        let mut deep = String::new();
        for _ in 0..MAX_JSON_DEPTH {
            deep.push('[');
        }
        deep.push(']');
        assert_eq!(check(deep.as_bytes()), None);
        deep.insert(0, '[');
        assert_eq!(check(deep.as_bytes()), Some(Violation::TooDeep));
        assert_eq!(
            check(br#"{"a":1,"a":2}"#),
            Some(Violation::DuplicateKey),
            "flat duplicate"
        );
        assert_eq!(
            check(br#"{"a":{"a":1},"a":2}"#),
            Some(Violation::DuplicateKey)
        );
        // Same name in sibling objects is not a duplicate.
        assert_eq!(check(br#"{"x":{"a":1},"y":{"a":2}}"#), None);
        assert_eq!(check(br#""\u00e9""#), None);
        // Size is the reader's job; the structural scan only refuses nesting.
        assert_eq!(check(&vec![b'x'; MAX_REQUEST_BYTES + 1]), None);
        assert_eq!(
            check(b"\xff\xfe"),
            None,
            "invalid UTF-8 is left to the SDK parser"
        );
    }

    #[test]
    fn object_keys_are_compared_after_json_unescaping() {
        for frame in [
            r#"{"a":1,"\u0061":2}"#,
            r#"{"a":[{"é":1,"\u00E9":2}]}"#,
            r#"{"😀":1,"\ud83D\uDE00":2}"#,
            r#"{"/":1,"\/":2}"#,
            r#"{"\"":1,"\u0022":2}"#,
        ] {
            assert_eq!(
                check(frame.as_bytes()),
                Some(Violation::DuplicateKey),
                "{frame}"
            );
        }
        for frame in [
            r#"{"a":1,"\u0041":2}"#,
            r#"{"é":1,"e\u0301":2}"#,
            r#"[{"a":1},{"\u0061":2}]"#,
            r#"{"a":[{"\u0061":2}],"x":"a"}"#,
            r#"{"\ud800":1,"\ud800":2}"#, // malformed escape is left to the SDK
        ] {
            assert_eq!(check(frame.as_bytes()), None, "{frame}");
        }
    }

    #[test]
    fn wide_object_admits_distinct_keys_and_refuses_a_late_duplicate() {
        use std::fmt::Write as _;

        let mut frame = String::from("{");
        for index in 0..16_000 {
            write!(frame, r#""key{index}":0,"#).unwrap();
        }
        let prefix_len = frame.len();
        frame.push_str(r#""different":0}"#);
        assert!(frame.len() < MAX_REQUEST_BYTES);
        assert_eq!(check(frame.as_bytes()), None);
        frame.truncate(prefix_len);
        frame.push_str(r#""\u006bey0":0}"#);
        assert_eq!(check(frame.as_bytes()), Some(Violation::DuplicateKey));
    }

    #[test]
    fn reader_caps_wire_bytes_including_lf_and_crlf() {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                use tokio::io::AsyncReadExt;

                for delimiter in [b"\n".as_slice(), b"\r\n"] {
                    // Pad valid JSON with whitespace across several input chunks.
                    let mut frame = b"{}".to_vec();
                    frame.resize(MAX_REQUEST_BYTES - delimiter.len(), b' ');
                    frame.extend_from_slice(delimiter);
                    let mut input = frame.clone();
                    input.extend_from_slice(b"[]\n");
                    let mut reader = AdmittedReader::new(input.as_slice());
                    let mut out = Vec::new();
                    reader.read_to_end(&mut out).await.unwrap();
                    assert_eq!(out, input);
                    assert_eq!(reader.violation, None);

                    frame.insert(2, b' ');
                    assert_eq!(frame.len(), MAX_REQUEST_BYTES + 1);
                    let mut reader = AdmittedReader::new(frame.as_slice());
                    let mut out = Vec::new();
                    reader.read_to_end(&mut out).await.unwrap();
                    assert!(out.is_empty());
                    assert_eq!(reader.violation, Some(Violation::TooLarge));
                }

                let partial = vec![b' '; MAX_REQUEST_BYTES];
                for len in [MAX_REQUEST_BYTES - 1, MAX_REQUEST_BYTES] {
                    let mut reader = AdmittedReader::new(&partial[..len]);
                    let mut out = Vec::new();
                    reader.read_to_end(&mut out).await.unwrap();
                    assert!(out.is_empty());
                    assert_eq!(
                        reader.violation,
                        (len == MAX_REQUEST_BYTES).then_some(Violation::TooLarge)
                    );
                }
            });
    }

    #[test]
    fn reader_delivers_every_frame_from_one_chunk() {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(async {
                use tokio::io::AsyncReadExt;
                let input = b"{\"id\":1}\n{\"id\":2}\n{\"id\":3}\n";
                let mut reader = AdmittedReader::new(&input[..]);
                let mut out = Vec::new();
                reader.read_to_end(&mut out).await.unwrap();
                assert_eq!(out, b"{\"id\":1}\n{\"id\":2}\n{\"id\":3}\n");
                assert_eq!(reader.violation, None);
            });
    }

    #[test]
    fn reader_frames_across_chunks_and_closes_on_violation() {
        tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .build()
            .unwrap()
            .block_on(async {
                use tokio::io::AsyncReadExt;
                let input = b"{\"id\":1}\n{\"id\":2,\"id\":3}\n{\"id\":4}\n";
                let mut reader = AdmittedReader::new(&input[..]);
                let mut out = Vec::new();
                reader.read_to_end(&mut out).await.unwrap();
                assert_eq!(
                    out, b"{\"id\":1}\n",
                    "frames after a violation are never delivered"
                );
                assert_eq!(reader.violation, Some(Violation::DuplicateKey));

                // A frame split across many small reads is reassembled before checking.
                let input = b"{\"id\":\n1}";
                let mut reader = AdmittedReader::new(&input[..]);
                let mut out = Vec::new();
                reader.read_to_end(&mut out).await.unwrap();
                assert_eq!(out, b"{\"id\":\n", "newline delimits even mid-object");
                assert!(reader.violation.is_none());
            });
    }
}
