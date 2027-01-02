//! The messages Node's JSON.parse gives for text that is not JSON, word for
//! word, because Seerr sends them back as they are. Positions count UTF-16
//! units, as JavaScript does.

/// Node's message for text JSON.parse refuses, or None if it is valid JSON
pub fn parse_error(text: &str) -> Option<String> {
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut p = Parser { s: &units, i: 0 };
    let result = p.document();
    result.err().map(|e| e.message(text, &units))
}

/// body-parser's strict mode: a body must start with { or [. Its message swaps
/// the text for # marks, asks JSON.parse about that, then puts the text back.
pub fn strict_body_error(text: &str) -> Option<String> {
    let first = text
        .chars()
        .find(|c| !matches!(c, ' ' | '\t' | '\n' | '\r'));
    match first {
        Some('{') | Some('[') => parse_error(text),
        _ => {
            let first = first?;
            let index = text.find(first)?;
            let marked = format!(
                "{}{}",
                &text[..index],
                "#".repeat(text[index..].encode_utf16().count())
            );
            let message = parse_error(&marked).unwrap_or_default();
            // Each run of # becomes the text at the same place
            let original: Vec<u16> = text.encode_utf16().collect();
            let start16 = text[..index].encode_utf16().count();
            let mut out = String::new();
            let mut rest = message.as_str();
            while let Some(at) = rest.find('#') {
                out.push_str(&rest[..at]);
                let run = rest[at..].chars().take_while(|c| *c == '#').count();
                let end = (start16 + run).min(original.len());
                out.push_str(&String::from_utf16_lossy(&original[start16..end]));
                rest = &rest[at + run..];
            }
            out.push_str(rest);
            Some(out)
        }
    }
}

enum Fail {
    End,
    Token(usize),
    Number(usize),
    At(&'static str, usize),
}

impl Fail {
    fn message(&self, text: &str, units: &[u16]) -> String {
        let (template, pos) = match self {
            Fail::End => return "Unexpected end of JSON input".into(),
            Fail::Token(pos) => return unexpected_token(text, units, *pos),
            Fail::Number(pos) => ("Unexpected number in JSON", *pos),
            Fail::At(t, pos) => (*t, *pos),
        };
        let (line, column) = line_and_column(units, pos);
        format!("{template} at position {pos} (line {line} column {column})")
    }
}

fn line_and_column(units: &[u16], pos: usize) -> (usize, usize) {
    let mut line = 1;
    let mut start = 0;
    let mut i = 0;
    while i < pos.min(units.len()) {
        match units[i] {
            0x0A => {
                line += 1;
                start = i + 1;
            }
            0x0D => {
                line += 1;
                if units.get(i + 1) == Some(&0x0A) && i + 1 < pos {
                    i += 1;
                }
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    (line, pos - start + 1)
}

fn unexpected_token(_text: &str, units: &[u16], pos: usize) -> String {
    const CONTEXT: usize = 10;
    let len = units.len();
    let token = String::from_utf16_lossy(&units[pos..(pos + 1).min(len)]);
    let slice = |a: usize, b: usize| String::from_utf16_lossy(&units[a.min(len)..b.min(len)]);
    if len < CONTEXT * 2 + 1 {
        format!(
            "Unexpected token '{token}', \"{}\" is not valid JSON",
            slice(0, len)
        )
    } else if pos < CONTEXT {
        format!(
            "Unexpected token '{token}', \"{}\"... is not valid JSON",
            slice(0, pos + CONTEXT)
        )
    } else if pos < len - CONTEXT {
        format!(
            "Unexpected token '{token}', ...\"{}\"... is not valid JSON",
            slice(pos - CONTEXT, pos + CONTEXT)
        )
    } else {
        format!(
            "Unexpected token '{token}', ...\"{}\" is not valid JSON",
            slice(pos - CONTEXT, len)
        )
    }
}

struct Parser<'a> {
    s: &'a [u16],
    i: usize,
}

fn is_digit(c: u16) -> bool {
    (b'0' as u16..=b'9' as u16).contains(&c)
}

impl Parser<'_> {
    fn peek(&self) -> Option<u16> {
        self.s.get(self.i).copied()
    }

    fn skip_space(&mut self) {
        while matches!(self.peek(), Some(0x20 | 0x09 | 0x0A | 0x0D)) {
            self.i += 1;
        }
    }

    fn document(&mut self) -> Result<(), Fail> {
        self.skip_space();
        self.value()?;
        self.skip_space();
        if self.i < self.s.len() {
            return Err(Fail::At(
                "Unexpected non-whitespace character after JSON",
                self.i,
            ));
        }
        Ok(())
    }

    fn value(&mut self) -> Result<(), Fail> {
        match self.peek() {
            None => Err(Fail::End),
            Some(0x22) => self.string(),
            Some(0x7B) => self.object(),
            Some(0x5B) => self.array(),
            Some(c) if c == b'-' as u16 || is_digit(c) => self.number(),
            Some(c) if c == b't' as u16 => self.literal("true"),
            Some(c) if c == b'f' as u16 => self.literal("false"),
            Some(c) if c == b'n' as u16 => self.literal("null"),
            Some(_) => Err(Fail::Token(self.i)),
        }
    }

    fn literal(&mut self, word: &str) -> Result<(), Fail> {
        for c in word.encode_utf16() {
            match self.peek() {
                None => return Err(Fail::End),
                Some(x) if x == c => self.i += 1,
                Some(_) => return Err(Fail::Token(self.i)),
            }
        }
        Ok(())
    }

    fn string(&mut self) -> Result<(), Fail> {
        self.i += 1;
        loop {
            match self.peek() {
                None => return Err(Fail::At("Unterminated string in JSON", self.i)),
                Some(0x22) => {
                    self.i += 1;
                    return Ok(());
                }
                Some(0x5C) => {
                    self.i += 1;
                    match self.peek() {
                        None => return Err(Fail::End),
                        Some(c) if b"\"\\/bfnrt".iter().any(|b| *b as u16 == c) => self.i += 1,
                        Some(c) if c == b'u' as u16 => {
                            self.i += 1;
                            for _ in 0..4 {
                                match self.peek() {
                                    Some(h)
                                        if (h as u8 as u16 == h)
                                            && (h as u8).is_ascii_hexdigit() =>
                                    {
                                        self.i += 1
                                    }
                                    _ => {
                                        return Err(Fail::At("Bad Unicode escape in JSON", self.i));
                                    }
                                }
                            }
                        }
                        Some(_) => return Err(Fail::At("Bad escaped character in JSON", self.i)),
                    }
                }
                Some(c) if c < 0x20 => {
                    return Err(Fail::At(
                        "Bad control character in string literal in JSON",
                        self.i,
                    ));
                }
                Some(_) => self.i += 1,
            }
        }
    }

    fn number(&mut self) -> Result<(), Fail> {
        if self.peek() == Some(b'-' as u16) {
            self.i += 1;
            if !self.peek().is_some_and(is_digit) {
                return Err(Fail::At("No number after minus sign in JSON", self.i));
            }
        }
        if self.peek() == Some(b'0' as u16) {
            self.i += 1;
            if self.peek().is_some_and(is_digit) {
                return Err(Fail::Number(self.i));
            }
        } else {
            while self.peek().is_some_and(is_digit) {
                self.i += 1;
            }
        }
        if self.peek() == Some(b'.' as u16) {
            self.i += 1;
            if !self.peek().is_some_and(is_digit) {
                return Err(Fail::At("Unterminated fractional number in JSON", self.i));
            }
            while self.peek().is_some_and(is_digit) {
                self.i += 1;
            }
        }
        if matches!(self.peek(), Some(c) if c == b'e' as u16 || c == b'E' as u16) {
            self.i += 1;
            if matches!(self.peek(), Some(c) if c == b'+' as u16 || c == b'-' as u16) {
                self.i += 1;
            }
            if !self.peek().is_some_and(is_digit) {
                return Err(Fail::At(
                    "Exponent part is missing a number in JSON",
                    self.i,
                ));
            }
            while self.peek().is_some_and(is_digit) {
                self.i += 1;
            }
        }
        Ok(())
    }

    fn array(&mut self) -> Result<(), Fail> {
        self.i += 1;
        self.skip_space();
        if self.peek() == Some(0x5D) {
            self.i += 1;
            return Ok(());
        }
        loop {
            self.skip_space();
            self.value()?;
            self.skip_space();
            match self.peek() {
                Some(0x2C) => self.i += 1,
                Some(0x5D) => {
                    self.i += 1;
                    return Ok(());
                }
                _ => {
                    return Err(Fail::At(
                        "Expected ',' or ']' after array element in JSON",
                        self.i,
                    ));
                }
            }
        }
    }

    fn object(&mut self) -> Result<(), Fail> {
        self.i += 1;
        self.skip_space();
        match self.peek() {
            Some(0x7D) => {
                self.i += 1;
                return Ok(());
            }
            Some(0x22) => {}
            _ => return Err(Fail::At("Expected property name or '}' in JSON", self.i)),
        }
        loop {
            self.string()?;
            self.skip_space();
            if self.peek() != Some(0x3A) {
                return Err(Fail::At("Expected ':' after property name in JSON", self.i));
            }
            self.i += 1;
            self.skip_space();
            self.value()?;
            self.skip_space();
            match self.peek() {
                Some(0x2C) => {
                    self.i += 1;
                    self.skip_space();
                    if self.peek() != Some(0x22) {
                        return Err(Fail::At(
                            "Expected double-quoted property name in JSON",
                            self.i,
                        ));
                    }
                }
                Some(0x7D) => {
                    self.i += 1;
                    return Ok(());
                }
                _ => {
                    return Err(Fail::At(
                        "Expected ',' or '}' after property value in JSON",
                        self.i,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages taken from Node 22
    #[test]
    fn matches_node() {
        let cases = [
            (
                "not json",
                "Unexpected token 'o', \"not json\" is not valid JSON",
            ),
            (
                "{\"a\":1,}",
                "Expected double-quoted property name in JSON at position 7 (line 1 column 8)",
            ),
            (
                "{\"a\" 1}",
                "Expected ':' after property name in JSON at position 5 (line 1 column 6)",
            ),
            (
                "{a:1}",
                "Expected property name or '}' in JSON at position 1 (line 1 column 2)",
            ),
            (
                "[1,2",
                "Expected ',' or ']' after array element in JSON at position 4 (line 1 column 5)",
            ),
            (
                "{\"a\":1",
                "Expected ',' or '}' after property value in JSON at position 6 (line 1 column 7)",
            ),
            (
                "\"abc",
                "Unterminated string in JSON at position 4 (line 1 column 5)",
            ),
            (
                "{\"a\":\"b\\x\"}",
                "Bad escaped character in JSON at position 8 (line 1 column 9)",
            ),
            (
                "{\"a\":\"\\u12G4\"}",
                "Bad Unicode escape in JSON at position 10 (line 1 column 11)",
            ),
            (
                "{\"a\":-}",
                "No number after minus sign in JSON at position 6 (line 1 column 7)",
            ),
            (
                "{\"a\":1e}",
                "Exponent part is missing a number in JSON at position 7 (line 1 column 8)",
            ),
            (
                "{\"a\":1.}",
                "Unterminated fractional number in JSON at position 7 (line 1 column 8)",
            ),
            (
                "{\"a\":1} x",
                "Unexpected non-whitespace character after JSON at position 8 (line 1 column 9)",
            ),
            ("", "Unexpected end of JSON input"),
            ("tru", "Unexpected end of JSON input"),
            (
                "{\"a\":tr}",
                "Unexpected token '}', \"{\"a\":tr}\" is not valid JSON",
            ),
            (
                "{\"a\":01}",
                "Unexpected number in JSON at position 6 (line 1 column 7)",
            ),
            ("[1,]", "Unexpected token ']', \"[1,]\" is not valid JSON"),
            (
                "{\"abcdefghijklmnopqrstuvwxyz0123456789\":x}",
                "Unexpected token 'x', ...\"23456789\":x}\" is not valid JSON",
            ),
            (
                "xaaaaaaaaaaaaaaaaaaaa",
                "Unexpected token 'x', \"xaaaaaaaaa\"... is not valid JSON",
            ),
            (
                "xaaaaaaaaaaaaaaaaaaa",
                "Unexpected token 'x', \"xaaaaaaaaaaaaaaaaaaa\" is not valid JSON",
            ),
            (
                "[1,1,1,1,1,1,1,1,1,1,x1,1,1,1,1,1,1]",
                "Unexpected token 'x', ...\"1,1,1,1,1,x1,1,1,1,1\"... is not valid JSON",
            ),
            (
                "{",
                "Expected property name or '}' in JSON at position 1 (line 1 column 2)",
            ),
            ("[", "Unexpected end of JSON input"),
            ("{\"a\":", "Unexpected end of JSON input"),
            ("\"\\", "Unexpected end of JSON input"),
            (
                "\"\\u12",
                "Bad Unicode escape in JSON at position 5 (line 1 column 6)",
            ),
            (
                "-01",
                "Unexpected number in JSON at position 2 (line 1 column 3)",
            ),
            (
                "{\"a\":1,\r\"b\"  x}",
                "Expected ':' after property name in JSON at position 13 (line 2 column 6)",
            ),
            (
                "{\"a\":1,\r\n\"b\"  x}",
                "Expected ':' after property name in JSON at position 14 (line 2 column 6)",
            ),
            (
                "\"😀\" x",
                "Unexpected non-whitespace character after JSON at position 5 (line 1 column 6)",
            ),
            ("[.5]", "Unexpected token '.', \"[.5]\" is not valid JSON"),
        ];
        for (text, want) in cases {
            assert_eq!(parse_error(text).as_deref(), Some(want), "{text:?}");
        }
        assert_eq!(
            parse_error("{\"a\":[1,2.5e-3,true,null,\"\\u00e9\"]}"),
            None
        );
    }

    #[test]
    fn strict_bodies_show_the_first_character() {
        assert_eq!(
            strict_body_error("not json").as_deref(),
            Some("Unexpected token 'n', \"not json\" is not valid JSON")
        );
        assert_eq!(strict_body_error("{\"a\":1}"), None);
    }
}
