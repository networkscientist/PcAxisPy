//! Parser turning the token stream into a `PxTable`.

use crate::lexer::{LexError, Lexer, Token};
use crate::model::{MetaEntry, PxTable, PxVariable};

#[derive(Debug)]
pub struct ParseError {
    pub line: usize,
    pub message: String,
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "PCAXIS parse error at line {}: {}",
            self.line, self.message
        )
    }
}

impl From<LexError> for ParseError {
    fn from(e: LexError) -> Self {
        ParseError {
            line: e.line,
            message: e.message,
        }
    }
}

/// Split a lexed keyword into its base form and language suffix.
/// `NOTE[sv]` -> ("NOTE", Some("sv")); `TITLE` -> ("TITLE", None).
fn split_lang_suffix(full: &str) -> (String, Option<String>) {
    if let Some(open) = full.find('[')
        && let Some(close) = full.rfind(']')
        && close == full.len() - 1
        && open < close
    {
        let base = &full[..open];
        let lang = full[open + 1..close].to_lowercase();
        if !lang.is_empty() {
            return (base.to_string(), Some(lang));
        }
    }
    (full.to_string(), None)
}

pub fn parse_px(input: &str) -> Result<PxTable, ParseError> {
    parse_px_lang(input, None)
}

/// Parse a PCAXIS table, optionally preferring a language variant
/// (`KEYWORD[xx]` clauses) for variable names and value labels.
///
/// Per-keyword silent fallback: when a requested variant is missing,
/// the unsuffixed (declared) form is used.
pub fn parse_px_lang(input: &str, language: Option<&str>) -> Result<PxTable, ParseError> {
    let tokens = Lexer::new(input).tokenize()?;
    let mut p = Parser { tokens, pos: 0 };
    p.table(language.map(|l| l.to_lowercase()))
}

/// Metadata-only parse: identical validation to [`parse_px_lang`] —
/// DATA is fully lexed and its value count checked against the
/// dimension product — but the per-cell values are discarded instead
/// of retained. Cost stays O(file); the `Vec<Option<f64>>` payload is
/// never allocated. Used by `PxFile` for metadata-only construction
/// (issue #1).
pub fn parse_px_metadata(input: &str, language: Option<&str>) -> Result<PxTable, ParseError> {
    let tokens = Lexer::new(input).tokenize()?;
    let mut p = Parser { tokens, pos: 0 };
    p.table_mode(language.map(|l| l.to_lowercase()), DataMode::CountOnly)
}

/// Whether `table()` retains DATA values or merely counts them.
#[derive(Clone, Copy, PartialEq)]
enum DataMode {
    Retain,
    CountOnly,
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    /// Look at the current token without consuming it.
    fn peek(&self) -> Token {
        self.tokens.get(self.pos).cloned().unwrap_or(Token::Eof)
    }

    fn next(&mut self) -> Token {
        let t = self.peek();
        if !matches!(t, Token::Eof) {
            self.pos += 1;
        }
        t
    }

    fn table(&mut self, language: Option<String>) -> Result<PxTable, ParseError> {
        self.table_mode(language, DataMode::Retain)
    }

    fn table_mode(
        &mut self,
        language: Option<String>,
        data_mode: DataMode,
    ) -> Result<PxTable, ParseError> {
        let mut metadata: std::collections::BTreeMap<String, Vec<MetaEntry>> =
            std::collections::BTreeMap::new();
        let mut stub: Vec<PxVariable> = Vec::new();
        let mut headings: Vec<PxVariable> = Vec::new();
        let mut data: Vec<Option<f64>> = Vec::new();
        let mut n_data_values: usize = 0;
        // Track VALUES per variable code so STUB/HEADINGS can attach them.
        let mut values_map: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        // Translated dimension-name lists per language, e.g.
        // STUB[sv] -> ("Uppgifter", "År"), kept for positional pairing.
        let mut stub_langs: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();
        let mut headings_langs: std::collections::HashMap<String, Vec<String>> =
            std::collections::HashMap::new();

        let mut guard = 0usize;
        loop {
            guard += 1;
            if guard > 500_000 {
                return Err(ParseError {
                    line: 0,
                    message: "input unreasonably large / malformed".into(),
                });
            }
            match self.peek() {
                Token::Eof => break,
                Token::Keyword(raw_kw) => {
                    self.next(); // consume keyword
                    // Split `KEYWORD[lang]` into base keyword + language.
                    // Keywords are case-insensitive per the PX spec:
                    // canonicalize to uppercase for dispatch and for the
                    // metadata key (bare *values* stay case-preserved —
                    // the lexer no longer uppercases them).
                    let (kw, lang) = split_lang_suffix(&raw_kw);
                    let kw = kw.to_uppercase();
                    let subkeys = match self.peek() {
                        Token::Subkeys(s) => {
                            self.next();
                            s
                        }
                        _ => Vec::new(),
                    };
                    if !matches!(self.peek(), Token::Equals) {
                        return Err(ParseError {
                            line: 0,
                            message: format!("expected `=` after keyword {kw}"),
                        });
                    }
                    self.next(); // consume '='

                    match kw.as_str() {
                        "DATA" => {
                            let (vals, n_seen) = self.read_data_values(data_mode)?;
                            data = vals;
                            n_data_values = n_seen;
                        }
                        "VALUES" => {
                            let mut entry = self.read_meta_values()?;
                            entry.subkeys = subkeys.clone();
                            entry.language = lang.clone();
                            if let Some(code) = subkeys.first() {
                                values_map.insert(code.clone(), entry.values.clone());
                            }
                            // Keep the raw record: metadata holds every
                            // keyword=value pair (DATA excepted), keyed by
                            // base keyword; the entry carries its language.
                            metadata.entry(kw).or_default().push(entry);
                        }
                        "STUB" | "HEADING" | "HEADINGS" => {
                            let mut entry = self.read_meta_values()?;
                            entry.subkeys = subkeys.clone();
                            entry.language = lang.clone();
                            if let Some(l) = &lang {
                                // Translated name list, e.g.
                                // HEADING[sv]="Uppgifter","År".
                                let target = if kw == "STUB" {
                                    &mut stub_langs
                                } else {
                                    &mut headings_langs
                                };
                                target.insert(l.clone(), entry.values.clone());
                            } else {
                                let dims: Vec<PxVariable> = entry
                                    .values
                                    .iter()
                                    .map(|code| {
                                        let values =
                                            values_map.get(code).cloned().unwrap_or_default();
                                        PxVariable {
                                            code: code.clone(),
                                            values,
                                        }
                                    })
                                    .collect();
                                if kw == "STUB" {
                                    stub = dims;
                                } else {
                                    headings = dims;
                                }
                            }
                            metadata.entry(kw).or_default().push(entry);
                        }
                        _ => {
                            let mut entry = self.read_meta_values()?;
                            entry.subkeys = subkeys.clone();
                            entry.language = lang;
                            metadata.entry(kw).or_default().push(entry);
                        }
                    }
                }
                t => {
                    return Err(ParseError {
                        line: 0,
                        message: format!("expected keyword, got {t:?}"),
                    });
                }
            }
        }

        // Re-resolve STUB/HEADINGS now that all VALUES clauses are known.
        for d in stub.iter_mut().chain(headings.iter_mut()) {
            if d.values.is_empty()
                && let Some(v) = values_map.get(&d.code)
            {
                d.values = v.clone();
            }
        }

        // Language selection: translate variable names positionally
        // (STUB[sv] pairs with STUB by position) and re-resolve values
        // by translated name. Silent per-item fallback: anything the
        // requested language doesn't provide keeps its default form.
        if let Some(lang) = language {
            let translate =
                |dims: &mut [PxVariable],
                 langs: &std::collections::HashMap<String, Vec<String>>| {
                    if let Some(names) = langs.get(&lang)
                        && names.len() == dims.len()
                    {
                        for (d, name) in dims.iter_mut().zip(names.iter()) {
                            if let Some(vals) = values_map.get(name) {
                                d.code = name.clone();
                                d.values = vals.clone();
                            }
                            // else: keep default name+values (fallback).
                        }
                    }
                    // Length mismatch -> keep defaults entirely.
                };
            translate(&mut stub, &stub_langs);
            translate(&mut headings, &headings_langs);
        }

        let table = PxTable {
            metadata,
            stub,
            headings,
            data: match data_mode {
                // CountOnly: parsed values were discarded as they
                // were lexed; only the count survived, for
                // is_consistent().
                DataMode::Retain => data,
                DataMode::CountOnly => Vec::new(),
            },
            n_data_values,
        };
        if !table.is_consistent() {
            return Err(ParseError {
                line: 0,
                message: format!(
                    "DATA has {} values but dimensions imply {} cells \
                     (stub {:?}, headings {:?})",
                    table.n_data_values,
                    table.n_cells(),
                    table
                        .stub
                        .iter()
                        .map(|d| d.code.as_str())
                        .collect::<Vec<_>>(),
                    table
                        .headings
                        .iter()
                        .map(|d| d.code.as_str())
                        .collect::<Vec<_>>(),
                ),
            });
        }
        Ok(table)
    }

    /// `= value1,value2,... ;` (quoted or bare), commas may be omitted in VALUES.
    /// Bare values are legal per the PX spec: `DECIMALS=0;`, `COPYRIGHT=YES;`.
    /// Function-style values like `TLIST(A1)` are folded into one string.
    fn read_meta_values(&mut self) -> Result<MetaEntry, ParseError> {
        let mut values = Vec::new();
        loop {
            match self.next() {
                Token::Str(s) => values.push(s),
                Token::Raw(s) => values.push(s),
                Token::Keyword(s) => {
                    // Fold `FUNC(a,b)` forms (e.g. TIMEVAL's TLIST(A1)).
                    let mut v = s;
                    if let Token::Subkeys(subs) = self.peek() {
                        v.push('(');
                        v.push_str(&subs.join(","));
                        v.push(')');
                        self.next();
                    }
                    values.push(v);
                }
                Token::Comma => {} // separators are optional
                Token::Semicolon => break,
                t => {
                    return Err(ParseError {
                        line: 0,
                        message: format!("unexpected token {t:?} in metadata value"),
                    });
                }
            }
        }
        Ok(MetaEntry {
            subkeys: Vec::new(),
            values,
            language: None,
        })
    }

    /// DATA payload: whitespace/newline separated numbers or `..`, ends at `;`
    /// (the PX spec often doubles it: `;;`). Values may be quoted, e.g. `".."`.
    ///
    /// In `CountOnly` mode values are validated and counted but discarded
    /// immediately — the cell vector is never built; the vector returned
    /// is empty and the count is carried in `n_seen`.
    fn read_data_values(
        &mut self,
        data_mode: DataMode,
    ) -> Result<(Vec<Option<f64>>, usize), ParseError> {
        let mut out = Vec::with_capacity(1024);
        let mut n_seen: usize = 0;
        loop {
            match self.next() {
                Token::Raw(raw) => {
                    if raw == ".." || raw == "." || raw == "..." || raw == "-" {
                        n_seen += 1;
                        if data_mode == DataMode::Retain {
                            out.push(None);
                        }
                    } else {
                        let v = parse_number(&raw)?;
                        n_seen += 1;
                        if data_mode == DataMode::Retain {
                            out.push(Some(v));
                        }
                    }
                }
                Token::Str(s) => {
                    // Quoted data values: `".."`, `"..."`, `"-"` (Hagstofa),
                    // `""` or a quoted number.
                    if s == ".." || s == "." || s == "..." || s == "-" || s.is_empty() {
                        n_seen += 1;
                        if data_mode == DataMode::Retain {
                            out.push(None);
                        }
                    } else {
                        let v = parse_number(s.trim())?;
                        n_seen += 1;
                        if data_mode == DataMode::Retain {
                            out.push(Some(v));
                        }
                    }
                }
                Token::Comma => {} // tolerate commas as separators too
                Token::Semicolon => {
                    // PX spec terminator is `;;`. Some producers (INE Spain)
                    // end *every* data line with `;` and only the final one
                    // with `;;`. If `;;`, we're done. A single `;` is the
                    // end only when what follows is a new keyword or EOF;
                    // otherwise it is a line separator — rewind and continue.
                    if matches!(self.peek(), Token::Semicolon) {
                        self.next();
                        break;
                    }
                    let save = self.pos;
                    match self.next() {
                        Token::Keyword(_) | Token::Eof => break,
                        _ => {
                            // Not a keyword: the `;` was a line separator.
                            self.pos = save;
                        }
                    }
                }
                Token::Eof => {
                    return Err(ParseError {
                        line: 0,
                        message: "DATA section ended without a terminating `;` \
                                 (truncated file?)"
                            .into(),
                    });
                }
                t => {
                    return Err(ParseError {
                        line: 0,
                        message: format!(
                            "unsupported token in DATA ({t:?}); \
                             KEYWORD=CELLS compressed DATA is not supported"
                        ),
                    });
                }
            }
        }
        Ok((out, n_seen))
    }
}

fn parse_number(s: &str) -> Result<f64, ParseError> {
    s.parse::<f64>().map_err(|_| ParseError {
        line: 0,
        message: format!("invalid number `{s}` in DATA"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"
CHARSET="ANSI";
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
    fn parses_minimal_table() {
        let t = parse_px(SAMPLE).unwrap();
        assert_eq!(t.stub.len(), 1);
        assert_eq!(t.stub[0].code, "Region");
        assert_eq!(t.stub[0].values.len(), 4);
        assert_eq!(t.headings[0].code, "Year");
        assert_eq!(t.headings[0].values, vec!["2020", "2021", "2022"]);
        assert_eq!(t.n_cells(), 12);
        assert_eq!(t.data.len(), 12);
        assert_eq!(t.data[4], None); // the `..` (5th value in flat order)
        assert_eq!(t.data[0], Some(1.0));
        assert_eq!(t.data[11], Some(12.0));
        // Unknown keywords survive into metadata (incl. hyphenated ones).
        assert!(t.metadata.contains_key("TITLE"));
        assert!(t.metadata.contains_key("AXIS-VERSION"));
        assert!(t.metadata.contains_key("SUBJECT-AREA"));
        let title = &t.metadata["TITLE"][0];
        assert_eq!(title.values[0], r#"Sample table "demo";"#);
        // `;;` inside quotes is an escaped literal semicolon.
        let esc = parse_px(r#"TITLE="a;;b";DATA=1;"#).unwrap();
        assert_eq!(esc.metadata["TITLE"][0].values, vec!["a;b"]);
    }

    #[test]
    fn accepts_headings_plural() {
        let src = r#"STUB="A";VALUES("A")="a1","a2";HEADINGS="B","C";
VALUES("B")="b1";VALUES("C")="c1","c2";DATA=1 2 3 4;"#;
        let t = parse_px(src).unwrap();
        assert_eq!(t.headings.len(), 2);
        assert_eq!(t.n_cells(), 4);
        assert_eq!(t.data, vec![Some(1.0), Some(2.0), Some(3.0), Some(4.0)]);
    }

    #[test]
    fn catches_size_mismatch() {
        let bad = SAMPLE.replace("10 11 12", "10 11");
        assert!(parse_px(&bad).is_err());
    }

    #[test]
    fn hyphen_is_missing_value() {
        // Hagstofa (Iceland) uses bare and quoted `-` as nil markers
        // (corpus/Iceland__DOM0401.px, 2026-12 harvest).
        // 1 stub value x 4 heading values = 4 cells; `-` and quoted "-"
        // are nil, the others parse.
        let src = r#"STUB="A";VALUES("A")="a1";HEADING="B";
VALUES("B")="b1","b2","b3","b4";DATA=1 - "-" 4;"#;
        let t = parse_px(src).unwrap();
        assert_eq!(t.n_cells(), 4);
        assert_eq!(t.data, vec![Some(1.0), None, None, Some(4.0)]);
    }

    #[test]
    fn rejects_cells_compression() {
        let src = r#"STUB="A";VALUES("A")="a1";HEADING="B";VALUES("B")="b1";DATA=CELLS(1);"#;
        let err = parse_px(src).unwrap_err();
        assert!(err.message.contains("CELLS"));
    }
}
