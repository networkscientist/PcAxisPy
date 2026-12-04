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

pub fn parse_px(input: &str) -> Result<PxTable, ParseError> {
    let tokens = Lexer::new(input).tokenize()?;
    let mut p = Parser { tokens, pos: 0 };
    p.table()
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

    fn table(&mut self) -> Result<PxTable, ParseError> {
        let mut metadata: std::collections::BTreeMap<String, Vec<MetaEntry>> =
            std::collections::BTreeMap::new();
        let mut stub: Vec<PxVariable> = Vec::new();
        let mut headings: Vec<PxVariable> = Vec::new();
        let mut data: Vec<Option<f64>> = Vec::new();
        // Track VALUES per variable code so STUB/HEADINGS can attach them.
        let mut values_map: std::collections::HashMap<String, Vec<String>> =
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
                Token::Keyword(kw) => {
                    self.next(); // consume keyword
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
                            data = self.read_data_values()?;
                        }
                        "VALUES" => {
                            let mut entry = self.read_meta_values()?;
                            entry.subkeys = subkeys.clone();
                            if let Some(code) = subkeys.first() {
                                values_map.insert(code.clone(), entry.values.clone());
                            }
                            // Keep the raw record: metadata holds every
                            // keyword=value pair (DATA excepted).
                            metadata.entry(kw).or_default().push(entry);
                        }
                        "STUB" | "HEADING" | "HEADINGS" => {
                            let mut entry = self.read_meta_values()?;
                            entry.subkeys = subkeys.clone();
                            let dims: Vec<PxVariable> = entry
                                .values
                                .iter()
                                .map(|code| {
                                    let values = values_map.get(code).cloned().unwrap_or_default();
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
                        _ => {
                            let mut entry = self.read_meta_values()?;
                            entry.subkeys = subkeys.clone();
                            metadata.entry(kw).or_default().push(entry);
                        }
                    }
                }
                t => {
                    return Err(ParseError {
                        line: 0,
                        message: format!("expected keyword, got {t:?}"),
                    })
                }
            }
        }

        // Re-resolve STUB/HEADINGS now that all VALUES clauses are known.
        for d in stub.iter_mut().chain(headings.iter_mut()) {
            if d.values.is_empty() {
                if let Some(v) = values_map.get(&d.code) {
                    d.values = v.clone();
                }
            }
        }

        let table = PxTable {
            metadata,
            stub,
            headings,
            data,
        };
        if !table.is_consistent() {
            return Err(ParseError {
                line: 0,
                message: format!(
                    "DATA has {} values but dimensions imply {} cells \
                     (stub {:?}, headings {:?})",
                    table.data.len(),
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
                    })
                }
            }
        }
        Ok(MetaEntry {
            subkeys: Vec::new(),
            values,
        })
    }

    /// DATA payload: whitespace/newline separated numbers or `..`, ends at `;`
    /// (the PX spec often doubles it: `;;`). Values may be quoted, e.g. `".."`.
    fn read_data_values(&mut self) -> Result<Vec<Option<f64>>, ParseError> {
        let mut out = Vec::with_capacity(1024);
        loop {
            match self.next() {
                Token::Raw(raw) => {
                    let v = if raw == ".." || raw == "." || raw == "..." {
                        None
                    } else {
                        Some(parse_number(&raw)?)
                    };
                    out.push(v);
                }
                Token::Str(s) => {
                    // Quoted data values: `".."`, `"..."` or a quoted number.
                    let v = if s == ".." || s == "." || s == "..." || s.is_empty() {
                        None
                    } else {
                        Some(parse_number(s.trim())?)
                    };
                    out.push(v);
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
                t => {
                    return Err(ParseError {
                        line: 0,
                        message: format!(
                            "unsupported token in DATA ({t:?}); \
                             KEYWORD=CELLS compressed DATA is not supported"
                        ),
                    })
                }
            }
        }
        Ok(out)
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
    fn rejects_cells_compression() {
        let src = r#"STUB="A";VALUES("A")="a1";HEADING="B";VALUES("B")="b1";DATA=CELLS(1);"#;
        let err = parse_px(src).unwrap_err();
        assert!(err.message.contains("CELLS"));
    }
}
