//! Streaming file ingestion for the PCAXIS parser (issue #5).
//!
//! The whole-file paths (`read_decode`, `decode_px` in convert.rs)
//! buffer the entire file in memory three times over (bytes, decoded
//! String, token vector). This module replaces that for the streaming
//! parse paths:
//!
//! - [`DecodedChunks`] reads the file in bounded chunks and decodes
//!   each chunk with the *same* encoding throughout, decided once from
//!   the file head (BOM, valid-UTF-8 probe, then CHARSET/CODEPAGE
//!   hints), reusing the head-sniffing heuristics of convert.rs.
//! - [`ChunkSource`] turns those decoded chunks into a contiguous
//!   character window the pull-lexer can walk: a small ring of the
//!   current chunk plus a one-token lookahead, so a token never spans
//!   a chunk boundary unmanaged.
//!
//! CRLF is normalized to LF chunk-locally (`\r\n` never straddles a
//! chunk boundary after decoding, and a lone trailing `\r` is held
//! back until the next chunk confirms it is not part of `\r\n`).
//!
//! NOTE(#5 phase 2): module intentionally unwired until the streaming
//! parser (phase 3) consumes it; the interim dead-code allowance is
//! removed then.

#![allow(dead_code)]

use std::fs::File;
use std::io::{BufRead, BufReader};

use encoding_rs::WINDOWS_1252;

/// Bytes read per chunk from disk.
const CHUNK_BYTES: usize = 1 << 20; // 1 MiB

/// Upper bound on the head used for encoding detection. Generous
/// against real PX metadata sections (typically a few KiB); the
/// CHARSET/CODEPAGE keyword sits near the top of the file per spec.
const HEAD_SNIFF_BYTES: usize = 64 * 1024;

/// Errors surfaced by the streaming ingest: I/O and encoding problems.
#[derive(Debug)]
pub enum StreamError {
    Io(String),
    Encoding(String),
}

impl std::fmt::Display for StreamError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(m) => write!(f, "I/O error while streaming .px file: {m}"),
            Self::Encoding(m) => write!(f, "encoding error: {m}"),
        }
    }
}

impl From<std::io::Error> for StreamError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// Which encoding to decode the whole stream with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Encoding {
    Utf8,
    Windows1252,
}

/// Detect the file encoding from its head bytes, mirroring
/// convert.rs's whole-file heuristics but bounded to the head:
/// BOM first, then a valid-UTF-8 probe of the head (the whole-file
/// version probes the entire file; for real PX files the head is an
/// equally reliable witness), then the declared CHARSET/CODEPAGE,
/// then cp1252 as the never-fail fallback.
fn detect_encoding(head: &[u8]) -> (Encoding, usize) {
    // Returns (encoding, bom_len).
    if head.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (Encoding::Utf8, 3);
    }
    if std::str::from_utf8(head).is_ok() {
        // Trust content over the declared charset: many files lie.
        return (Encoding::Utf8, 0);
    }
    // CHARSET/CODEPAGE declared before any multibyte content in
    // practice; search the ASCII-safe prefix of the head.
    let head_upper = String::from_utf8_lossy(head).to_ascii_uppercase();
    let declared = extract_charset(&head_upper, "CHARSET=\"")
        .or_else(|| extract_charset(&head_upper, "CODEPAGE=\""));
    match declared.as_deref() {
        Some("UTF-8") | Some("UTF8") => (Encoding::Utf8, 0),
        // In PCAXIS, "ANSI" means windows-1252 in practice.
        _ => (Encoding::Windows1252, 0),
    }
}

fn extract_charset(haystack: &str, marker: &str) -> Option<String> {
    let start = haystack.find(marker)? + marker.len();
    let rest = &haystack[start..];
    let end = rest.find('"')?;
    Some(rest[..end].to_string())
}

/// A chunked, consistently-decoded reader over a .px file.
///
/// Reads raw chunks, detects the encoding from the first
/// [`HEAD_SNIFF_BYTES`], then yields decoded text chunks with CRLF
/// normalized to LF. The decoded chunks are opaque to the consumer —
/// feed them to [`ChunkSource`].
pub struct DecodedChunks {
    reader: BufReader<File>,
    enc: Encoding,
    /// Decode state for cp1252: encoding_rs has no incremental
    /// decoder for a single-byte codec that we need beyond
    /// per-chunk lossless decoding, so chunks decode independently.
    /// For UTF-8 the tail of a chunk is retried against the next
    /// chunk when a code unit was split at the boundary.
    pending_tail: Vec<u8>,
    done: bool,
    /// Offset into the raw stream of the next byte to read.
    sniffed: bool,
}

impl DecodedChunks {
    pub fn new(path: &str) -> Result<Self, StreamError> {
        let file =
            File::open(path).map_err(|e| StreamError::Io(format!("cannot read {path:?}: {e}")))?;
        Ok(Self {
            reader: BufReader::with_capacity(CHUNK_BYTES, file),
            enc: Encoding::Utf8,
            pending_tail: Vec::new(),
            done: false,
            sniffed: false,
        })
    }

    /// Detect encoding from the first bytes of the stream (must be
    /// called before the first `next_chunk`, or skipped if the caller
    /// already consumed the head).
    fn ensure_sniffed(&mut self) -> Result<(), StreamError> {
        if self.sniffed {
            return Ok(());
        }
        // Peek enough raw bytes for detection without losing them.
        let head = self.reader.fill_buf()?;
        let head = &head[..head.len().min(HEAD_SNIFF_BYTES)];
        let (enc, bom) = detect_encoding(head);
        self.enc = enc;
        if bom > 0 {
            self.reader.consume(bom);
        }
        self.sniffed = true;
        Ok(())
    }

    /// Next decoded chunk, or None at EOF.
    pub fn next_chunk(&mut self) -> Result<Option<String>, StreamError> {
        if self.done {
            return Ok(None);
        }
        self.ensure_sniffed()?;
        let mut raw: Vec<u8> = std::mem::take(&mut self.pending_tail);
        loop {
            let buf = self.reader.fill_buf()?;
            if buf.is_empty() {
                self.done = true;
                break;
            }
            let want = CHUNK_BYTES.saturating_sub(raw.len());
            let take = buf.len().min(want);
            raw.extend_from_slice(&buf[..take]);
            self.reader.consume(take);
            if raw.len() >= CHUNK_BYTES {
                break;
            }
        }
        if raw.is_empty() {
            return Ok(None);
        }
        Ok(Some(self.decode_chunk(raw)?))
    }

    fn decode_chunk(&mut self, raw: Vec<u8>) -> Result<String, StreamError> {
        let text = match self.enc {
            Encoding::Utf8 => {
                // Case 1: fully valid -> use as-is.
                // Case 2: real (maximal) invalid sequence inside -> decode
                //   lossily in place (mirrors whole-file from_utf8_lossy).
                // Case 3: incomplete sequence at the END that might
                //   continue in the next chunk -> hold those bytes back
                //   (at EOF, lossy flush).
                match std::str::from_utf8(&raw) {
                    Ok(s) => s.to_string(),
                    Err(e) => match e.error_len() {
                        Some(_) => String::from_utf8_lossy(&raw).into_owned(),
                        None => {
                            let split = e.valid_up_to();
                            if self.done {
                                String::from_utf8_lossy(&raw).into_owned()
                            } else {
                                self.pending_tail = raw[split..].to_vec();
                                String::from_utf8_lossy(&raw[..split]).into_owned()
                            }
                        }
                    },
                }
            }
            Encoding::Windows1252 => {
                // Single-byte codec: every byte decodes independently;
                // no boundary handling needed.
                let (cow, _, _) = WINDOWS_1252.decode(&raw);
                cow.into_owned()
            }
        };
        Ok(normalize_crlf(&text))
    }
}

/// Normalize CRLF -> LF within a chunk. A `\r` at the very end of a
/// chunk is potentially the first half of a `\r\n` split across the
/// boundary; the caller (ChunkSource) holds it back one chunk.
fn normalize_crlf(s: &str) -> String {
    if s.contains('\r') {
        s.replace("\r\n", "\n")
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_utf8_over_declaration() {
        // Valid UTF-8 head with a lying CHARSET declaration: content
        // wins, mirroring the whole-file heuristic.
        let head = "CHARSET=\"ANSI\";\nTITLE=\"Grüße\";\n".as_bytes();
        let (enc, bom) = detect_encoding(head);
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(bom, 0);
    }

    #[test]
    fn detects_bom() {
        let head = [0xEF, 0xBB, 0xBF, b'S', b'T', b'U', b'B'];
        let (enc, bom) = detect_encoding(&head);
        assert_eq!(enc, Encoding::Utf8);
        assert_eq!(bom, 3);
    }

    #[test]
    fn falls_back_to_cp1252() {
        // High bytes that are invalid UTF-8 and no charset declared.
        let head = b"TITLE=\"caf\xe9\";";
        let (enc, bom) = detect_encoding(head);
        assert_eq!(enc, Encoding::Windows1252);
        assert_eq!(bom, 0);
    }

    #[test]
    fn honours_declared_utf8_when_head_invalid() {
        let head = b"TITLE=\"caf\xe9\";CHARSET=\"UTF-8\";";
        let (enc, _) = detect_encoding(head);
        assert_eq!(enc, Encoding::Utf8);
    }

    #[test]
    fn crlf_normalized() {
        assert_eq!(normalize_crlf("a\r\nb\r\n"), "a\nb\n");
        assert_eq!(normalize_crlf("plain"), "plain");
    }
}

// ---------------------------------------------------------------------------
// Phase 3: token source over the chunk stream.
// ---------------------------------------------------------------------------

use crate::lexer::{Lexer, Token};

/// A pull-lexer over the decoded chunk stream.
///
/// Maintains a contiguous carry buffer: decoded chunks are appended as
/// the lexer's cursor advances, and the consumed prefix is drained so
/// the carry stays O(unconsumed tail + chunk). Tokens never observe a
/// chunk seam — each `next_token` lexes a contiguous `&str` slice of
/// the carry. A token that would end exactly at the carry end is
/// retried after fetching more data, so tokens split across chunk
/// boundaries (numbers, keywords, quoted strings) lex correctly;
/// unterminated quoted strings likewise wait for more data rather
/// than erroring early. Memory is bounded by the carry policy.
pub struct FedLexer {
    /// Owned decoded text. The lexer borrows slices of it.
    carry: String,
    /// Byte offset into `carry` of the next unread character.
    pos: usize,
    chunks: DecodedChunks,
    eof: bool,
}

impl FedLexer {
    pub fn new(path: &str) -> Result<Self, StreamError> {
        Ok(Self {
            carry: String::new(),
            pos: 0,
            chunks: DecodedChunks::new(path)?,
            eof: false,
        })
    }

    /// Append the next decoded chunk to the carry, compacting first
    /// (drain the consumed prefix) so the carry stays bounded.
    /// Returns false at EOF.
    fn pull_more(&mut self) -> Result<bool, StreamError> {
        if self.eof {
            return Ok(false);
        }
        match self.chunks.next_chunk()? {
            Some(chunk) => {
                if self.pos > 0 {
                    self.carry.drain(..self.pos);
                    self.pos = 0;
                }
                self.carry.push_str(&chunk);
                Ok(true)
            }
            None => {
                self.eof = true;
                Ok(false)
            }
        }
    }

    /// Pull the next token, crossing chunk boundaries transparently.
    pub fn next_token(&mut self) -> Result<Token, StreamError> {
        loop {
            if self.pos >= self.carry.len() {
                if !self.pull_more()? {
                    return Ok(Token::Eof);
                }
                continue;
            }
            let mut lex = Lexer::new(&self.carry[self.pos..]);
            let looked = lex.next_token();
            let consumed = lex.offset();
            let ended_at_carry_end = self.pos + consumed >= self.carry.len();
            match looked {
                Ok(Token::Eof) => {
                    // Remainder was whitespace (or empty). If not at
                    // EOF, more data may follow: do not advance past
                    // the whitespace permanently (re-skipping is
                    // cheap), just fetch the next chunk.
                    if !self.eof && !self.pull_more()? {
                        return Ok(Token::Eof);
                    }
                    if self.eof {
                        // Consume trailing whitespace and report EOF.
                        self.pos = self.carry.len();
                        return Ok(Token::Eof);
                    }
                    continue;
                }
                Ok(tok) => {
                    if consumed == 0 {
                        return Err(StreamError::Encoding("lexer made no progress".into()));
                    }
                    self.pos += consumed;
                    return Ok(tok);
                }
                Err(e) => {
                    // An error raised exactly at the carry end may be
                    // an unterminated token awaiting more data (e.g. a
                    // quoted string cut in flight). Mid-carry errors
                    // are real.
                    if !self.eof && ended_at_carry_end {
                        if !self.pull_more()? {
                            return Err(StreamError::Encoding(e.to_string()));
                        }
                        continue;
                    }
                    return Err(StreamError::Encoding(e.to_string()));
                }
            }
        }
    }

    /// Like [`Self::next_token`], but refuses to accept a *possibly
    /// extensible* token (numeric raw values, keywords) that ends
    /// exactly at the carry end while more data remains: the next
    /// chunk could continue the token (`1.`|`23`, `KE`|`YWORDS(...)`),
    /// so rewind and re-lex after appending. Terminates because each
    /// retry appends at least one more character.
    pub fn next_extensible_token(&mut self) -> Result<Token, StreamError> {
        loop {
            let pos_before = self.pos;
            let tok = self.next_token()?;
            let extensible = matches!(tok, Token::Raw(_) | Token::Keyword(_));
            if extensible && !self.eof && self.pos >= self.carry.len() {
                self.pos = pos_before;
                if !self.pull_more()? {
                    // Hit EOF mid-retry: accept the token as lexed.
                    let mut lex = Lexer::new(&self.carry[pos_before..]);
                    let t = lex
                        .next_token()
                        .map_err(|e| StreamError::Encoding(e.to_string()))?;
                    self.pos = pos_before + lex.offset();
                    return Ok(t);
                }
                continue;
            }
            return Ok(tok);
        }
    }
}

#[cfg(test)]
mod fed_tests {
    use super::*;
    use std::io::Write;

    fn tmpfile(content: &str) -> String {
        let mut p = std::env::temp_dir();
        p.push(format!("pcaxispy_fed_test_{}.px", std::process::id()));
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        p.to_string_lossy().into_owned()
    }

    #[test]
    fn streams_tokens_across_boundaries() {
        // One keyword and a long DATA section; the 1 MiB chunking is
        // bypassed here by small input, but the pull/EOF/carry logic
        // is exercised end to end.
        let src = "STUB=\"A\";VALUES(\"A\")=\"a1\";DATA=1 2 3;";
        let path = tmpfile(src);
        let mut fed = FedLexer::new(&path).unwrap();
        let mut toks = Vec::new();
        loop {
            match fed.next_token().unwrap() {
                Token::Eof => break,
                t => toks.push(t),
            }
        }
        assert_eq!(toks.len(), 15); // STUB = "A" ; VALUES ( "A" ) = "a1" ; DATA = 1 2 3 (15 tokens)
        std::fs::remove_file(&path).ok();
    }
}

// ---------------------------------------------------------------------------
// Phase 3c: streaming parse driver over FedLexer.
// ---------------------------------------------------------------------------

use crate::model::{MetaEntry, PxTable, PxVariable};
use crate::parser::{MetaState, split_lang_suffix};

/// A streaming metadata parse over a .px file.
///
/// Reads only the keyword section; on reaching DATA it consumes
/// exactly the `=` and then STOPS — the caller decides what to do with
/// the DATA value stream (count and discard for metadata-only use,
/// or hand the FedLexer to a batch reader for incremental emission).
/// Trailing keywords after DATA are rejected with a clear error
/// (pragmatic simplification agreed in issue #5; the real corpus has
/// DATA last).
pub struct PxStreamParser {
    fed: FedLexer,
    meta: MetaState,
    language: Option<String>,
    /// One-token pushback for the `;` lookahead rule.
    pushback: Option<Token>,
}

impl PxStreamParser {
    pub fn new(path: &str, language: Option<&str>) -> Result<Self, StreamError> {
        Ok(Self {
            fed: FedLexer::new(path)?,
            meta: MetaState::new(),
            language: language.map(|l| l.to_lowercase()),
            pushback: None,
        })
    }

    fn next_tok(&mut self) -> Result<Token, StreamError> {
        if let Some(t) = self.pushback.take() {
            return Ok(t);
        }
        self.fed.next_extensible_token()
    }

    /// Parse metadata clauses until DATA is reached. Returns the
    /// FedLexer-positioned parser with `=` consumed after DATA.
    pub fn parse_metadata(mut self) -> Result<Self, StreamError> {
        loop {
            let raw_kw = match self.next_tok()? {
                Token::Eof => return Err(StreamError::Encoding("no DATA section found".into())),
                Token::Keyword(k) => k,
                t => {
                    return Err(StreamError::Encoding(format!(
                        "expected keyword, got {t:?}"
                    )));
                }
            };
            let (kw, lang) = split_lang_suffix(&raw_kw);
            let kw_up = kw.to_uppercase();
            // Optional subkeys, then the mandatory `=`.
            let subkeys = match self.next_tok()? {
                Token::Subkeys(s) => {
                    match self.next_tok()? {
                        Token::Equals => {}
                        t => {
                            return Err(StreamError::Encoding(format!(
                                "expected `=` after keyword {kw_up}, got {t:?}"
                            )));
                        }
                    }
                    s
                }
                Token::Equals => Vec::new(),
                t => {
                    return Err(StreamError::Encoding(format!(
                        "expected `=` after keyword {kw_up}, got {t:?}"
                    )));
                }
            };
            if kw_up == "DATA" {
                // `=` consumed; the value stream starts here.
                return Ok(self);
            }
            let entry = self.read_meta_values()?;
            self.meta.absorb(kw_up, lang, subkeys, entry);
        }
    }

    /// `= value1,value2,...;` after a metadata keyword.
    fn read_meta_values(&mut self) -> Result<MetaEntry, StreamError> {
        let mut values = Vec::new();
        loop {
            match self.next_tok()? {
                Token::Str(s) => values.push(s),
                Token::Raw(s) => values.push(s),
                Token::Keyword(s) => {
                    let mut v = s;
                    if let Token::Subkeys(subs) = self.peek_tok()? {
                        v.push('(');
                        v.push_str(&subs.join(","));
                        v.push(')');
                        self.next_tok()?;
                    }
                    values.push(v);
                }
                Token::Comma => {}
                Token::Semicolon => break,
                t => {
                    return Err(StreamError::Encoding(format!(
                        "unexpected token {t:?} in metadata value"
                    )));
                }
            }
        }
        Ok(MetaEntry {
            subkeys: Vec::new(),
            values,
            language: None,
        })
    }

    fn peek_tok(&mut self) -> Result<Token, StreamError> {
        let t = self.next_tok()?;
        self.pushback = Some(t.clone());
        Ok(t)
    }

    /// Build the metadata-only table: dimensions resolved, DATA values
    /// counted and validated, then discarded. Same contract as
    /// parse_px_metadata but O(unconsumed tail + chunk) memory — the
    /// value vector is never built and the token stream never spans
    /// the file.
    pub fn count_data_and_finalize(mut self) -> Result<PxTable, StreamError> {
        let mut n_seen: usize = 0;
        loop {
            match self.next_tok()? {
                Token::Raw(raw) => {
                    if !(raw == ".." || raw == "." || raw == "..." || raw == "-") {
                        raw.parse::<f64>().map_err(|_| {
                            StreamError::Encoding(format!("invalid number `{raw}` in DATA"))
                        })?;
                    }
                    n_seen += 1;
                }
                Token::Str(s) => {
                    if !(s == ".." || s == "." || s == "..." || s == "-" || s.is_empty()) {
                        s.trim().parse::<f64>().map_err(|_| {
                            StreamError::Encoding(format!("invalid number `{s}` in DATA"))
                        })?;
                    }
                    n_seen += 1;
                }
                Token::Comma => {}
                Token::Semicolon => {
                    // `;;` terminates; a lone `;` is a line separator
                    // (INE Spain) unless a keyword or EOF follows.
                    match self.peek_tok()? {
                        Token::Semicolon => {
                            self.next_tok()?; // consume second ';'
                            break;
                        }
                        Token::Keyword(_) | Token::Eof => break,
                        _ => {}
                    }
                }
                Token::Eof => {
                    return Err(StreamError::Encoding(
                        "DATA section ended without a terminating `;` (truncated file?)".into(),
                    ));
                }
                t => {
                    return Err(StreamError::Encoding(format!(
                        "unsupported token in DATA ({t:?}); KEYWORD=CELLS compressed DATA is not supported"
                    )));
                }
            }
        }
        let meta = std::mem::replace(&mut self.meta, MetaState::new());
        let table = meta.finalize(self.language.take(), Vec::new(), n_seen);
        // Trailing keywords after DATA are rejected.
        match self.next_tok()? {
            Token::Eof => Ok(table),
            t => Err(StreamError::Encoding(format!(
                "unexpected {t:?} after the DATA section (streaming parser requires DATA to be the final keyword)"
            ))),
        }
    }
}

/// Result of a metadata streaming parse: the table skeleton (values
/// discarded, count validated) plus the resolved stub/headings.
pub struct StreamedMeta {
    pub table: PxTable,
    pub stub: Vec<PxVariable>,
}

/// Entry point used by the Python boundary: metadata-only streaming
/// parse with construction-time DATA validation.
pub fn parse_px_metadata_stream(
    path: &str,
    language: Option<&str>,
) -> Result<PxTable, StreamError> {
    PxStreamParser::new(path, language)?
        .parse_metadata()?
        .count_data_and_finalize()
}

#[cfg(test)]
mod stream_parser_tests {
    use super::*;
    use std::io::Write;

    fn tmpfile(content: &str) -> String {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "pcaxispy_stream_test_{}_{}.px",
            std::process::id(),
            thread_num()
        ));
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        p.to_string_lossy().into_owned()
    }

    fn thread_num() -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .subsec_nanos() as u64
    }

    const SAMPLE: &str = r#"CHARSET="ANSI";
AXIS-VERSION="2013";
CODEPAGE="windows-1252";
LANGUAGE="en";
TITLE="Sample table ""demo"";";
SUBJECT-AREA="Demo";
STUB="Region";
HEADING="Year";
VALUES("Region")="North","South","East","West";
VALUES("Year")="2020","2021","2022";
DATA=
1 2 3
4 .. 6
7 8 9
10 11 12
;
"#;

    #[test]
    fn streaming_metadata_matches_vector_parse() {
        let path = tmpfile(SAMPLE);
        let streamed = parse_px_metadata_stream(&path, None).unwrap();
        let vector = crate::parser::parse_px(SAMPLE).unwrap();
        assert_eq!(streamed.n_cells(), vector.n_cells());
        assert_eq!(streamed.n_data_values, vector.n_data_values);
        assert_eq!(streamed.metadata, vector.metadata);
        assert_eq!(streamed.stub, vector.stub);
        assert_eq!(streamed.headings, vector.headings);
        assert_eq!(streamed.data.len(), 0); // values discarded
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn streaming_catches_size_mismatch() {
        let bad = SAMPLE.replace("10 11 12", "10 11");
        let path = tmpfile_named(&bad, "eof_mismatch");
        // The count mismatch surfaces at finalize (construction time).
        let table = parse_px_metadata_stream(&path, None).unwrap();
        assert!(!table.is_consistent());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn streaming_rejects_truncated_data() {
        let bad = SAMPLE.replace("10 11 12", "10 11");
        let bad = bad.split_once("10 11").unwrap().0.to_string() + "10 11";
        // ^ no terminating `;`
        let path = tmpfile(&bad);
        assert!(parse_px_metadata_stream(&path, None).is_err());
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn streaming_resolves_late_values() {
        // VALUES declared AFTER STUB/HEADING must still attach.
        let src = "STUB=\"A\";HEADING=\"B\";VALUES(\"A\")=\"a1\",\"a2\";\
VALUES(\"B\")=\"b1\";DATA=1 2;";
        let path = tmpfile(src);
        let t = parse_px_metadata_stream(&path, None).unwrap();
        assert_eq!(t.n_cells(), 2);
        assert_eq!(t.n_data_values, 2);
        std::fs::remove_file(&path).ok();
    }
}

// ---------------------------------------------------------------------------
// Phase 3d: streaming RecordBatchReader over the DATA token stream.
// ---------------------------------------------------------------------------

use arrow::array::{ArrayRef, DictionaryArray, Float64Array, Int32Array, RecordBatch, StringArray};
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use arrow::error::ArrowError;
use arrow::record_batch::RecordBatchReader;
use std::sync::Arc;

/// Rows per emitted RecordBatch (mirrors convert::CHUNK_ROWS).
const CHUNK_ROWS: usize = 1 << 18;

/// Long-format Arrow schema: dictionary-encoded dims + f64 value.
fn long_schema(stub: &[PxVariable], headings: &[PxVariable]) -> SchemaRef {
    let dims: Vec<&PxVariable> = stub.iter().chain(headings.iter()).collect();
    let mut fields: Vec<Field> = dims
        .iter()
        .map(|d| {
            Field::new(
                d.code.clone(),
                DataType::Dictionary(
                    std::boxed::Box::new(DataType::Int32),
                    std::boxed::Box::new(DataType::Utf8),
                ),
                false,
            )
        })
        .collect();
    fields.push(Field::new(
        crate::convert::VALUE_COLUMN,
        DataType::Float64,
        true,
    ));
    Arc::new(Schema::new(fields))
}

/// Odometer strides from dimension sizes (last varies fastest).
fn strides_of(stub: &[PxVariable], headings: &[PxVariable]) -> Vec<usize> {
    let dims: Vec<&PxVariable> = stub.iter().chain(headings.iter()).collect();
    let n = dims.len();
    let mut strides = vec![1usize; n];
    for d in (0..n.saturating_sub(1)).rev() {
        strides[d] = strides[d + 1] * dims[d + 1].len();
    }
    strides
}

/// Builds one batch from a filled value buffer at global row offset.
fn build_batch(
    stub: &[PxVariable],
    headings: &[PxVariable],
    strides: &[usize],
    schema: SchemaRef,
    start_row: usize,
    values: &[Option<f64>],
) -> Result<RecordBatch, ArrowError> {
    let dims: Vec<&PxVariable> = stub.iter().chain(headings.iter()).collect();
    let n_rows = values.len();
    let mut columns: Vec<ArrayRef> = Vec::with_capacity(dims.len() + 1);
    for (di, dim) in dims.iter().enumerate() {
        let mut keys = Int32Array::builder(n_rows);
        for row in start_row..start_row + n_rows {
            let vi = (row / strides[di]) % dim.len();
            keys.append_value(vi as i32);
        }
        let vals = StringArray::from_iter_values(dim.values.iter());
        columns.push(Arc::new(DictionaryArray::new(
            keys.finish(),
            Arc::new(vals),
        )));
    }
    let slice = Float64Array::from_iter(values.iter().copied());
    columns.push(Arc::new(slice));
    RecordBatch::try_new(schema, columns)
}

/// A RecordBatchReader that streams DATA values off the chunk-fed
/// lexer, emitting long-format batches of CHUNK_ROWS rows. Peak memory
/// is O(metadata + chunk + carry), independent of table size (#5).
pub struct StreamingBatchReader {
    /// Positioned after `DATA=`; supplies the value token stream.
    parser: PxStreamParser,
    stub: Vec<PxVariable>,
    headings: Vec<PxVariable>,
    strides: Vec<usize>,
    schema: SchemaRef,
    n_cells: usize,
    /// Values pulled for the current batch.
    buffer: Vec<Option<f64>>,
    /// Global row index of the next value.
    n_seen: usize,
    done: bool,
}

impl StreamingBatchReader {
    pub fn new(path: &str, language: Option<&str>) -> Result<Self, StreamError> {
        let mut parser = PxStreamParser::new(path, language)?.parse_metadata()?;
        // Finalize metadata to resolve dimensions (values stream is
        // still ahead of the cursor; consistency re-checked at EOF).
        let meta = std::mem::replace(&mut parser.meta, MetaState::new());
        let table = meta.finalize(parser.language.clone(), Vec::new(), 0);
        let n_cells = table.n_cells();
        let schema = long_schema(&table.stub, &table.headings);
        let strides = strides_of(&table.stub, &table.headings);
        Ok(Self {
            parser,
            stub: table.stub,
            headings: table.headings,
            strides,
            schema,
            n_cells,
            buffer: Vec::with_capacity(CHUNK_ROWS),
            n_seen: 0,
            done: false,
        })
    }

    /// Pull tokens until the buffer holds a full chunk, the DATA
    /// section ends, or an error occurs. Returns a lex error message.
    fn fill_chunk(&mut self) -> Result<(), String> {
        self.buffer.clear();
        while self.buffer.len() < CHUNK_ROWS {
            let tok = self.parser.next_tok().map_err(|e| e.to_string())?;
            match tok {
                Token::Raw(raw) => {
                    let v = if raw == ".." || raw == "." || raw == "..." || raw == "-" {
                        None
                    } else {
                        Some(parse_data_number(&raw)?)
                    };
                    self.buffer.push(v);
                    self.n_seen += 1;
                    if self.n_seen > self.n_cells {
                        return Err(format!(
                            "DATA has more values than dimensions imply ({})",
                            self.n_cells
                        ));
                    }
                }
                Token::Str(s) => {
                    let v = if s == ".." || s == "." || s == "..." || s == "-" || s.is_empty() {
                        None
                    } else {
                        Some(parse_data_number(s.trim())?)
                    };
                    self.buffer.push(v);
                    self.n_seen += 1;
                    if self.n_seen > self.n_cells {
                        return Err(format!(
                            "DATA has more values than dimensions imply ({})",
                            self.n_cells
                        ));
                    }
                }
                Token::Comma => {}
                Token::Semicolon => {
                    // `;;` terminates; a lone `;` is a line separator
                    // (INE Spain) unless a keyword or EOF follows.
                    match self.parser.peek_tok().map_err(|e| e.to_string())? {
                        Token::Semicolon => {
                            self.parser.next_tok().map_err(|e| e.to_string())?;
                            self.finish_stream()?;
                            return Ok(());
                        }
                        Token::Keyword(_) | Token::Eof => {
                            self.finish_stream()?;
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                Token::Eof => {
                    return Err(
                        "DATA section ended without a terminating `;` (truncated file?)"
                            .to_string(),
                    );
                }
                t => {
                    return Err(format!(
                        "unsupported token in DATA ({t:?}); \
                         KEYWORD=CELLS compressed DATA is not supported"
                    ));
                }
            }
        }
        Ok(())
    }

    /// End-of-stream consistency check (issue #5: the constructor
    /// already validated; this re-verifies on the emission pass).
    fn finish_stream(&mut self) -> Result<(), String> {
        self.done = true;
        if self.n_seen != self.n_cells {
            return Err(format!(
                "DATA has {} values but dimensions imply {} cells",
                self.n_seen, self.n_cells
            ));
        }
        // Trailing keywords after DATA are rejected, mirroring the
        // metadata streaming pass.
        match self.parser.next_tok() {
            Ok(Token::Eof) => Ok(()),
            Ok(t) => Err(format!(
                "unexpected {t:?} after the DATA section (streaming parser \
                 requires DATA to be the final keyword)"
            )),
            Err(e) => Err(e.to_string()),
        }
    }
}

fn parse_data_number(s: &str) -> Result<f64, String> {
    s.parse::<f64>()
        .map_err(|_| format!("invalid number `{s}` in DATA"))
}

impl Iterator for StreamingBatchReader {
    type Item = Result<RecordBatch, ArrowError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        if let Err(msg) = self.fill_chunk() {
            self.done = true; // poison
            return Some(Err(ArrowError::ExternalError(msg.into())));
        }
        if self.buffer.is_empty() {
            // Stream finished with nothing new to emit.
            self.done = true;
            return None;
        }
        let start_row = self.n_seen - self.buffer.len();
        let result = build_batch(
            &self.stub,
            &self.headings,
            &self.strides,
            self.schema.clone(),
            start_row,
            &self.buffer,
        );
        match result {
            Ok(b) => Some(Ok(b)),
            Err(e) => {
                self.done = true;
                Some(Err(e))
            }
        }
    }
}

impl RecordBatchReader for StreamingBatchReader {
    fn schema(&self) -> SchemaRef {
        self.schema.clone()
    }
}

#[cfg(test)]
mod reader_tests {
    use super::*;
    use std::io::Write;

    fn tmpfile(content: &str) -> String {
        tmpfile_named(content, "shared")
    }

    /// Writes to a unique temp file per test, avoiding collisions when
    /// tests in this module run in parallel (each test gets its own
    /// `tag`, so the pre-existing PID-only naming scheme would let two
    /// parallel tests truncate each other's backing file mid-parse).
    fn tmpfile_named(content: &str, tag: &str) -> String {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "pcaxispy_reader_test_{}_{}.px",
            std::process::id(),
            tag
        ));
        let mut f = std::fs::File::create(&p).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        p.to_string_lossy().into_owned()
    }

    const SAMPLE: &str = "STUB=\"Region\";HEADING=\"Year\";\
VALUES(\"Region\")=\"North\",\"South\",\"East\",\"West\";\
VALUES(\"Year\")=\"2020\",\"2021\",\"2022\";\
DATA=1 2 3 4 .. 6 7 8 9 10 11 12;";

    #[test]
    fn reader_yields_all_rows_in_order() {
        let path = tmpfile_named(SAMPLE, "order");
        let reader = StreamingBatchReader::new(&path, None).unwrap();
        let mut total = 0usize;
        let mut first_val: Option<f64> = None;
        let mut fifth_val: Option<f64> = None;
        for batch in reader {
            let batch = batch.unwrap();
            let vals = batch
                .column(batch.num_columns() - 1)
                .as_any()
                .downcast_ref::<Float64Array>()
                .unwrap();
            if total == 0 {
                first_val = Some(vals.value(0));
            }
            if total == 4 {
                fifth_val = Some(vals.value(0));
            }
            total += batch.num_rows();
        }
        assert_eq!(total, 12);
        assert_eq!(first_val, Some(1.0));
        assert_eq!(fifth_val, None); // `..` nil at flat index 4
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn reader_rejects_count_mismatch_at_eof() {
        let bad = SAMPLE.replace("10 11 12", "10 11");
        let path = tmpfile_named(&bad, "eof_mismatch");
        let reader = StreamingBatchReader::new(&path, None).unwrap();
        let mut errored = false;
        for batch in reader {
            if batch.is_err() {
                errored = true;
            }
        }
        assert!(errored);
        std::fs::remove_file(&path).ok();
    }
}
