//! Tokenizer for the PCAXIS keyword/value grammar.

use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// Keyword, uppercased as found (e.g. `STUB`, `VALUES`).
    Keyword(String),
    /// Subkey list content between parentheses.
    Subkeys(Vec<String>),
    Equals,
    Comma,
    Semicolon,
    /// A quoted string with PCAXIS escapes resolved.
    Str(String),
    /// A bare DATA value: number or `..`/`...` (nil) — kept verbatim.
    Raw(String),
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub line: usize,
    pub message: String,
}

impl fmt::Display for LexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "PCAXIS syntax error at line {}: {}", self.line, self.message)
    }
}

pub struct Lexer<'a> {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    _marker: std::marker::PhantomData<&'a ()>,
}

impl<'a> Lexer<'a> {
    pub fn new(input: &'a str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
            line: 1,
            _marker: std::marker::PhantomData,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek2(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if let Some(ch) = c {
            self.pos += 1;
            if ch == '\n' {
                self.line += 1;
            }
        }
        c
    }

    fn skip_ws_outside_strings(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.bump();
            } else if c == '/' && self.peek2() == Some('*') {
                // Block comment /* ... */
                self.bump();
                self.bump();
                loop {
                    match self.bump() {
                        Some('*') if self.peek() == Some('/') => {
                            self.bump();
                            break;
                        }
                        Some(_) => {}
                        None => break,
                    }
                }
            } else {
                break;
            }
        }
    }

    pub fn tokenize(mut self) -> Result<Vec<Token>, LexError> {
        let mut out = Vec::new();
        loop {
            self.skip_ws_outside_strings();
            let line = self.line;
            let Some(c) = self.peek() else { break };
            let tok = match c {
                '=' => {
                    self.bump();
                    Token::Equals
                }
                ',' => {
                    self.bump();
                    Token::Comma
                }
                ';' => {
                    self.bump();
                    Token::Semicolon
                }
                '(' => {
                    self.bump();
                    let subs = self.read_subkeys()?;
                    Token::Subkeys(subs)
                }
                '"' => Token::Str(self.read_quoted()?),
                '0'..='9' | '-' | '+' | '.' => Token::Raw(self.read_raw_value()),
                _ if c.is_ascii_alphabetic() => self.read_keyword()?,
                other => {
                    return Err(LexError {
                        line,
                        message: format!("unexpected character `{other}`"),
                    })
                }
            };
            out.push(tok);
        }
        out.push(Token::Eof);
        Ok(out)
    }

    /// Keywords may contain hyphens: AXIS-VERSION, SUBJECT-AREA, etc.
    /// A `[xx]` language suffix is kept as part of the keyword
    /// (e.g. `NOTE[sv]` -> `NOTE[sv]`).
    fn read_keyword(&mut self) -> Result<Token, LexError> {
        let start_line = self.line;
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                s.push(c);
                self.bump();
            } else {
                break;
            }
        }
        if s.is_empty() {
            return Err(LexError {
                line: start_line,
                message: "empty keyword".into(),
            });
        }
        // Optional language suffix: KEYWORD[sv], VALUES[en](...), ...
        if self.peek() == Some('[') {
            self.bump();
            let mut lang = String::new();
            while let Some(c) = self.peek() {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    lang.push(c);
                    self.bump();
                } else {
                    break;
                }
            }
            if self.peek() != Some(']') {
                return Err(LexError {
                    line: start_line,
                    message: "unterminated language suffix".into(),
                });
            }
            self.bump(); // ']'
            s.push('[');
            s.push_str(&lang);
            s.push(']');
        }
        Ok(Token::Keyword(s.to_uppercase()))
    }

    /// Read `(sub1,sub2)` — subkeys may be quoted or bare words.
    fn read_subkeys(&mut self) -> Result<Vec<String>, LexError> {
        let mut subs = Vec::new();
        loop {
            self.skip_ws_outside_strings();
            match self.peek() {
                Some('"') => subs.push(self.read_quoted()?),
                Some(',') => {
                    self.bump();
                }
                Some(')') => {
                    self.bump();
                    return Ok(subs);
                }
                Some(c) if c.is_ascii_alphanumeric() || c == '_' => {
                    let mut w = String::new();
                    while let Some(ch) = self.peek() {
                        if ch.is_ascii_alphanumeric() || ch == '_' {
                            w.push(ch);
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    subs.push(w);
                }
                Some(other) => {
                    return Err(LexError {
                        line: self.line,
                        message: format!("unexpected character `{other}` in subkey list"),
                    })
                }
                None => {
                    return Err(LexError {
                        line: self.line,
                        message: "unterminated subkey list".into(),
                    })
                }
            }
        }
    }

    /// Read a quoted string; resolves PCAXIS escapes:
    /// `""` -> `"`, `;;` -> `;`. Reading stops at an unescaped `"`.
    fn read_quoted(&mut self) -> Result<String, LexError> {
        let start_line = self.line;
        self.bump(); // opening quote
        let mut s = String::new();
        loop {
            match self.bump() {
                Some('"') if self.peek() == Some('"') => {
                    s.push('"');
                    self.bump();
                }
                Some('"') => return Ok(s),
                Some(';') if self.peek() == Some(';') => {
                    s.push(';');
                    self.bump();
                }
                Some(';') => s.push(';'),
                Some('\n') => {
                    // Newlines are legal inside long values.
                    s.push('\n');
                }
                Some(c) => s.push(c),
                None => {
                    return Err(LexError {
                        line: start_line,
                        message: "unterminated string".into(),
                    })
                }
            }
        }
    }

    /// Read a bare DATA value: digits, dot, sign, `e/E` exponent.
    /// `..`/`...` pass through verbatim and are interpreted by the parser.
    fn read_raw_value(&mut self) -> String {
        let mut s = String::new();
        while let Some(c) = self.peek() {
            if c.is_ascii_digit()
                || c == '.'
                || c == '-'
                || c == '+'
                || c == 'e'
                || c == 'E'
            {
                s.push(c);
                self.bump();
            } else {
                break;
            }
        }
        s
    }
}
