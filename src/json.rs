// SPDX-License-Identifier: GPL-3.0-only
use crate::error::{Error, ErrorCode, Result};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(u64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}

impl Json {
    pub fn object(entries: impl IntoIterator<Item = (&'static str, Json)>) -> Self {
        Self::Object(
            entries
                .into_iter()
                .map(|(key, value)| (key.to_owned(), value))
                .collect(),
        )
    }

    pub fn string(value: impl Into<String>) -> Self {
        Self::String(value.into())
    }

    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Object(values) => values.get(key),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(value) => Some(value),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match self {
            Self::Number(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(value) => Some(*value),
            _ => None,
        }
    }

    pub fn as_array(&self) -> Option<&[Self]> {
        match self {
            Self::Array(values) => Some(values),
            _ => None,
        }
    }

    pub fn parse(input: &str) -> Result<Self> {
        let mut parser = Parser {
            bytes: input.as_bytes(),
            position: 0,
            depth: 0,
        };
        let value = parser.value()?;
        parser.whitespace();
        if parser.position != parser.bytes.len() {
            return Err(parse_error("trailing JSON data"));
        }
        Ok(value)
    }

    pub fn render(&self) -> String {
        let mut output = String::new();
        self.write(&mut output);
        output
    }

    fn write(&self, output: &mut String) {
        match self {
            Self::Null => output.push_str("null"),
            Self::Bool(value) => output.push_str(if *value { "true" } else { "false" }),
            Self::Number(value) => output.push_str(&value.to_string()),
            Self::String(value) => write_string(output, value),
            Self::Array(values) => {
                output.push('[');
                for (index, value) in values.iter().enumerate() {
                    if index != 0 {
                        output.push(',');
                    }
                    value.write(output);
                }
                output.push(']');
            }
            Self::Object(values) => {
                output.push('{');
                for (index, (key, value)) in values.iter().enumerate() {
                    if index != 0 {
                        output.push(',');
                    }
                    write_string(output, key);
                    output.push(':');
                    value.write(output);
                }
                output.push('}');
            }
        }
    }
}

fn write_string(output: &mut String, value: &str) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{08}' => output.push_str("\\b"),
            '\u{0c}' => output.push_str("\\f"),
            c if c.is_control() => {
                use std::fmt::Write as _;
                write!(output, "\\u{:04x}", c as u32).unwrap();
            }
            c => output.push(c),
        }
    }
    output.push('"');
}

fn parse_error(message: impl Into<String>) -> Error {
    Error::new(ErrorCode::Remote, message)
}

struct Parser<'a> {
    bytes: &'a [u8],
    position: usize,
    depth: usize,
}

impl Parser<'_> {
    fn whitespace(&mut self) {
        while self
            .bytes
            .get(self.position)
            .is_some_and(|byte| byte.is_ascii_whitespace())
        {
            self.position += 1;
        }
    }

    fn value(&mut self) -> Result<Json> {
        self.whitespace();
        if self.depth > 128 {
            return Err(parse_error("JSON nesting is too deep"));
        }
        match self.bytes.get(self.position).copied() {
            Some(b'n') => {
                self.literal(b"null")?;
                Ok(Json::Null)
            }
            Some(b't') => {
                self.literal(b"true")?;
                Ok(Json::Bool(true))
            }
            Some(b'f') => {
                self.literal(b"false")?;
                Ok(Json::Bool(false))
            }
            Some(b'"') => self.string().map(Json::String),
            Some(b'0'..=b'9') => self.number().map(Json::Number),
            Some(b'[') => self.array().map(Json::Array),
            Some(b'{') => self.object(),
            _ => Err(parse_error("invalid or unsupported JSON value")),
        }
    }

    fn literal(&mut self, expected: &[u8]) -> Result<()> {
        if self
            .bytes
            .get(self.position..self.position + expected.len())
            == Some(expected)
        {
            self.position += expected.len();
            Ok(())
        } else {
            Err(parse_error("invalid JSON literal"))
        }
    }

    fn number(&mut self) -> Result<u64> {
        let start = self.position;
        while self
            .bytes
            .get(self.position)
            .is_some_and(u8::is_ascii_digit)
        {
            self.position += 1;
        }
        if self.bytes[start] == b'0' && self.position != start + 1 {
            return Err(parse_error("JSON numbers cannot contain leading zeroes"));
        }
        std::str::from_utf8(&self.bytes[start..self.position])
            .ok()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| parse_error("only non-negative integer JSON numbers are supported"))
    }

    fn string(&mut self) -> Result<String> {
        self.position += 1;
        let mut output = String::new();
        let mut start = self.position;
        loop {
            let byte = *self
                .bytes
                .get(self.position)
                .ok_or_else(|| parse_error("unterminated JSON string"))?;
            match byte {
                b'"' => {
                    let text = std::str::from_utf8(&self.bytes[start..self.position])
                        .map_err(|_| parse_error("JSON string is not UTF-8"))?;
                    output.push_str(text);
                    self.position += 1;
                    return Ok(output);
                }
                b'\\' => {
                    let text = std::str::from_utf8(&self.bytes[start..self.position])
                        .map_err(|_| parse_error("JSON string is not UTF-8"))?;
                    output.push_str(text);
                    self.position += 1;
                    let escaped = *self
                        .bytes
                        .get(self.position)
                        .ok_or_else(|| parse_error("unterminated JSON escape"))?;
                    self.position += 1;
                    match escaped {
                        b'"' => output.push('"'),
                        b'\\' => output.push('\\'),
                        b'/' => output.push('/'),
                        b'b' => output.push('\u{08}'),
                        b'f' => output.push('\u{0c}'),
                        b'n' => output.push('\n'),
                        b'r' => output.push('\r'),
                        b't' => output.push('\t'),
                        b'u' => {
                            let first = self.hex_quad()?;
                            if (0xd800..=0xdbff).contains(&first) {
                                if self.bytes.get(self.position..self.position + 2) != Some(b"\\u")
                                {
                                    return Err(parse_error("missing low JSON surrogate"));
                                }
                                self.position += 2;
                                let second = self.hex_quad()?;
                                if !(0xdc00..=0xdfff).contains(&second) {
                                    return Err(parse_error("invalid low JSON surrogate"));
                                }
                                let scalar = 0x10000
                                    + (((first as u32 - 0xd800) << 10) | (second as u32 - 0xdc00));
                                output.push(
                                    char::from_u32(scalar).ok_or_else(|| {
                                        parse_error("invalid JSON Unicode scalar")
                                    })?,
                                );
                            } else {
                                output.push(
                                    char::from_u32(first as u32).ok_or_else(|| {
                                        parse_error("invalid JSON Unicode scalar")
                                    })?,
                                );
                            }
                        }
                        _ => return Err(parse_error("invalid JSON escape")),
                    }
                    start = self.position;
                }
                0..=31 => return Err(parse_error("control byte in JSON string")),
                _ => self.position += 1,
            }
        }
    }

    fn hex_quad(&mut self) -> Result<u16> {
        let bytes = self
            .bytes
            .get(self.position..self.position + 4)
            .ok_or_else(|| parse_error("short JSON Unicode escape"))?;
        self.position += 4;
        let text = std::str::from_utf8(bytes).map_err(|_| parse_error("invalid Unicode escape"))?;
        u16::from_str_radix(text, 16).map_err(|_| parse_error("invalid Unicode escape"))
    }

    fn array(&mut self) -> Result<Vec<Json>> {
        self.position += 1;
        self.depth += 1;
        let mut values = Vec::new();
        self.whitespace();
        if self.bytes.get(self.position) == Some(&b']') {
            self.position += 1;
            self.depth -= 1;
            return Ok(values);
        }
        loop {
            values.push(self.value()?);
            self.whitespace();
            match self.bytes.get(self.position) {
                Some(b',') => self.position += 1,
                Some(b']') => {
                    self.position += 1;
                    self.depth -= 1;
                    return Ok(values);
                }
                _ => return Err(parse_error("invalid JSON array separator")),
            }
        }
    }

    fn object(&mut self) -> Result<Json> {
        self.position += 1;
        self.depth += 1;
        let mut values = BTreeMap::new();
        self.whitespace();
        if self.bytes.get(self.position) == Some(&b'}') {
            self.position += 1;
            self.depth -= 1;
            return Ok(Json::Object(values));
        }
        loop {
            self.whitespace();
            if self.bytes.get(self.position) != Some(&b'"') {
                return Err(parse_error("JSON object key must be a string"));
            }
            let key = self.string()?;
            self.whitespace();
            if self.bytes.get(self.position) != Some(&b':') {
                return Err(parse_error("JSON object key lacks a colon"));
            }
            self.position += 1;
            let value = self.value()?;
            if values.insert(key, value).is_some() {
                return Err(parse_error("duplicate JSON object key"));
            }
            self.whitespace();
            match self.bytes.get(self.position) {
                Some(b',') => self.position += 1,
                Some(b'}') => {
                    self.position += 1;
                    self.depth -= 1;
                    return Ok(Json::Object(values));
                }
                _ => return Err(parse_error("invalid JSON object separator")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_round_trip_and_unicode() {
        let value = Json::object([
            ("text", Json::string("中文\n\"ok\"")),
            ("number", Json::Number(8831)),
            ("flag", Json::Bool(true)),
            ("items", Json::Array(vec![Json::Null, Json::string("x")])),
        ]);
        assert_eq!(Json::parse(&value.render()).unwrap(), value);
        assert_eq!(
            Json::parse(r#""\ud83d\ude00""#).unwrap().as_str(),
            Some("😀")
        );
    }

    #[test]
    fn invalid_or_ambiguous_json_is_rejected() {
        for value in ["", "01", "-1", "1.5", "{\"x\":1,\"x\":2}", "true false"] {
            assert!(Json::parse(value).is_err(), "accepted {value}");
        }
    }
}
