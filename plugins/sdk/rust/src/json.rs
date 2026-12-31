//! Minimal self-contained JSON value, parser and serializer.
//!
//! The SDK deliberately avoids external crates so plugin executables can be
//! built offline with only a Rust toolchain. This module implements the JSON
//! subset needed by the v1 protocol (RFC 8259 objects, arrays, strings,
//! numbers, booleans and null).

use std::collections::BTreeMap;
use std::fmt;

/// Maximum nesting depth accepted by [`JsonValue::parse`].
const MAX_DEPTH: usize = 128;

/// A JSON object with deterministic (sorted) keys.
pub type JsonObject = BTreeMap<String, JsonValue>;

/// A parsed or constructed JSON value.
///
/// Numbers are stored as their validated JSON source text so integers and
/// floating point values round-trip without precision loss.
#[derive(Debug, Clone, PartialEq)]
pub enum JsonValue {
    Null,
    Bool(bool),
    Number(String),
    String(String),
    Array(Vec<JsonValue>),
    Object(JsonObject),
}

/// Error returned when parsing JSON fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonError {
    message: String,
}

impl JsonError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// Human-readable error description.
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl fmt::Display for JsonError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for JsonError {}

impl From<&str> for JsonError {
    fn from(value: &str) -> Self {
        Self::new(value)
    }
}

impl JsonValue {
    /// Builds an object from a list of keys and values.
    pub fn object<const N: usize>(entries: [(&str, JsonValue); N]) -> JsonValue {
        let mut object = JsonObject::new();
        for (key, value) in entries {
            object.insert(key.to_string(), value);
        }
        JsonValue::Object(object)
    }

    /// Builds an array value.
    pub fn array(items: impl IntoIterator<Item = JsonValue>) -> JsonValue {
        JsonValue::Array(items.into_iter().collect())
    }

    /// Parses a single JSON document. Trailing non-whitespace content is
    /// rejected.
    pub fn parse(input: &str) -> Result<JsonValue, JsonError> {
        let mut parser = Parser {
            input,
            bytes: input.as_bytes(),
            pos: 0,
        };
        parser.skip_whitespace();
        let value = parser.parse_value(0)?;
        parser.skip_whitespace();
        if parser.pos != parser.bytes.len() {
            return Err(JsonError::new(format!(
                "unexpected trailing content at byte {}",
                parser.pos
            )));
        }
        Ok(value)
    }

    /// Serializes the value as compact JSON.
    pub fn to_json_string(&self) -> String {
        let mut output = String::new();
        self.write_json(&mut output);
        output
    }

    /// Returns the member for `key` when this value is an object.
    pub fn get(&self, key: &str) -> Option<&JsonValue> {
        match self {
            JsonValue::Object(object) => object.get(key),
            _ => None,
        }
    }

    /// Returns the string contents when this value is a JSON string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            JsonValue::String(value) => Some(value),
            _ => None,
        }
    }

    /// Returns the boolean when this value is a JSON boolean.
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            JsonValue::Bool(value) => Some(*value),
            _ => None,
        }
    }

    /// Returns the signed integer when this value is an integral JSON number.
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            JsonValue::Number(raw) => raw.parse::<i64>().ok(),
            _ => None,
        }
    }

    /// Returns the unsigned integer when this value is an integral JSON number.
    pub fn as_u64(&self) -> Option<u64> {
        match self {
            JsonValue::Number(raw) => raw.parse::<u64>().ok(),
            _ => None,
        }
    }

    /// Returns the floating point value when this value is a JSON number.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            JsonValue::Number(raw) => raw.parse::<f64>().ok(),
            _ => None,
        }
    }

    /// Returns the items when this value is a JSON array.
    pub fn as_array(&self) -> Option<&[JsonValue]> {
        match self {
            JsonValue::Array(items) => Some(items),
            _ => None,
        }
    }

    /// Returns the map when this value is a JSON object.
    pub fn as_object(&self) -> Option<&JsonObject> {
        match self {
            JsonValue::Object(object) => Some(object),
            _ => None,
        }
    }

    /// Returns true when this value is JSON null.
    pub fn is_null(&self) -> bool {
        matches!(self, JsonValue::Null)
    }

    fn write_json(&self, output: &mut String) {
        match self {
            JsonValue::Null => output.push_str("null"),
            JsonValue::Bool(true) => output.push_str("true"),
            JsonValue::Bool(false) => output.push_str("false"),
            JsonValue::Number(raw) => output.push_str(raw),
            JsonValue::String(value) => write_json_string(value, output),
            JsonValue::Array(items) => {
                output.push('[');
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    item.write_json(output);
                }
                output.push(']');
            }
            JsonValue::Object(object) => {
                output.push('{');
                for (index, (key, value)) in object.iter().enumerate() {
                    if index > 0 {
                        output.push(',');
                    }
                    write_json_string(key, output);
                    output.push(':');
                    value.write_json(output);
                }
                output.push('}');
            }
        }
    }
}

impl fmt::Display for JsonValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_json_string())
    }
}

impl From<&str> for JsonValue {
    fn from(value: &str) -> Self {
        JsonValue::String(value.to_string())
    }
}

impl From<String> for JsonValue {
    fn from(value: String) -> Self {
        JsonValue::String(value)
    }
}

impl From<bool> for JsonValue {
    fn from(value: bool) -> Self {
        JsonValue::Bool(value)
    }
}

impl From<i64> for JsonValue {
    fn from(value: i64) -> Self {
        JsonValue::Number(value.to_string())
    }
}

impl From<i32> for JsonValue {
    fn from(value: i32) -> Self {
        JsonValue::Number(value.to_string())
    }
}

impl From<u64> for JsonValue {
    fn from(value: u64) -> Self {
        JsonValue::Number(value.to_string())
    }
}

impl From<usize> for JsonValue {
    fn from(value: usize) -> Self {
        JsonValue::Number(value.to_string())
    }
}

impl From<f64> for JsonValue {
    fn from(value: f64) -> Self {
        if value.is_finite() {
            JsonValue::Number(value.to_string())
        } else {
            JsonValue::Null
        }
    }
}

impl From<Vec<JsonValue>> for JsonValue {
    fn from(value: Vec<JsonValue>) -> Self {
        JsonValue::Array(value)
    }
}

impl From<JsonObject> for JsonValue {
    fn from(value: JsonObject) -> Self {
        JsonValue::Object(value)
    }
}

fn write_json_string(value: &str, output: &mut String) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000C}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                output.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => output.push(c),
        }
    }
    output.push('"');
}

struct Parser<'a> {
    input: &'a str,
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn skip_whitespace(&mut self) {
        while let Some(byte) = self.bytes.get(self.pos) {
            match byte {
                b' ' | b'\t' | b'\n' | b'\r' => self.pos += 1,
                _ => break,
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::new("JSON nesting too deep"));
        }
        self.skip_whitespace();
        let byte = self
            .peek()
            .ok_or_else(|| JsonError::new("unexpected end of JSON"))?;
        match byte {
            b'n' => {
                self.expect_literal("null")?;
                Ok(JsonValue::Null)
            }
            b't' => {
                self.expect_literal("true")?;
                Ok(JsonValue::Bool(true))
            }
            b'f' => {
                self.expect_literal("false")?;
                Ok(JsonValue::Bool(false))
            }
            b'"' => Ok(JsonValue::String(self.parse_string()?)),
            b'[' => self.parse_array(depth + 1),
            b'{' => self.parse_object(depth + 1),
            b'-' | b'0'..=b'9' => Ok(JsonValue::Number(self.parse_number()?)),
            _ => Err(JsonError::new(format!(
                "unexpected character at byte {}",
                self.pos
            ))),
        }
    }

    fn expect_literal(&mut self, literal: &str) -> Result<(), JsonError> {
        if self.input[self.pos..].starts_with(literal) {
            self.pos += literal.len();
            Ok(())
        } else {
            Err(JsonError::new(format!(
                "invalid literal at byte {}",
                self.pos
            )))
        }
    }

    fn parse_string(&mut self) -> Result<String, JsonError> {
        // Caller checked the opening quote.
        self.pos += 1;
        let mut output = String::new();
        loop {
            let remaining = &self.input[self.pos..];
            let bytes = remaining.as_bytes();
            let mut consumed = 0;
            while consumed < bytes.len() {
                let byte = bytes[consumed];
                if byte == b'"' || byte == b'\\' || byte < 0x20 {
                    break;
                }
                consumed += 1;
            }
            if consumed > 0 {
                output.push_str(&remaining[..consumed]);
                self.pos += consumed;
            }
            let byte = self
                .peek()
                .ok_or_else(|| JsonError::new("unterminated JSON string"))?;
            match byte {
                b'"' => {
                    self.pos += 1;
                    return Ok(output);
                }
                b'\\' => {
                    self.pos += 1;
                    self.parse_escape(&mut output)?;
                }
                _ => {
                    return Err(JsonError::new(format!(
                        "unescaped control character in string at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_escape(&mut self, output: &mut String) -> Result<(), JsonError> {
        let byte = self
            .peek()
            .ok_or_else(|| JsonError::new("unterminated JSON escape"))?;
        self.pos += 1;
        match byte {
            b'"' => output.push('"'),
            b'\\' => output.push('\\'),
            b'/' => output.push('/'),
            b'b' => output.push('\u{0008}'),
            b'f' => output.push('\u{000C}'),
            b'n' => output.push('\n'),
            b'r' => output.push('\r'),
            b't' => output.push('\t'),
            b'u' => {
                let unit = self.parse_hex4()?;
                if (0xD800..=0xDBFF).contains(&unit) {
                    if self.peek() != Some(b'\\') || self.bytes.get(self.pos + 1) != Some(&b'u') {
                        return Err(JsonError::new("unpaired UTF-16 high surrogate"));
                    }
                    self.pos += 2;
                    let low = self.parse_hex4()?;
                    if !(0xDC00..=0xDFFF).contains(&low) {
                        return Err(JsonError::new("invalid UTF-16 low surrogate"));
                    }
                    let code = 0x10000 + (((unit as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                    let character = char::from_u32(code)
                        .ok_or_else(|| JsonError::new("invalid Unicode scalar value"))?;
                    output.push(character);
                } else if (0xDC00..=0xDFFF).contains(&unit) {
                    return Err(JsonError::new("unpaired UTF-16 low surrogate"));
                } else {
                    let character = char::from_u32(unit as u32)
                        .ok_or_else(|| JsonError::new("invalid Unicode scalar value"))?;
                    output.push(character);
                }
            }
            _ => {
                return Err(JsonError::new(format!(
                    "invalid JSON escape at byte {}",
                    self.pos
                )));
            }
        }
        Ok(())
    }

    fn parse_hex4(&mut self) -> Result<u16, JsonError> {
        let start = self.pos;
        if self.pos + 4 > self.bytes.len() {
            return Err(JsonError::new("truncated Unicode escape"));
        }
        let mut value: u16 = 0;
        for index in 0..4 {
            let byte = self.bytes[start + index];
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err(JsonError::new("invalid Unicode escape")),
            };
            value = (value << 4) | digit as u16;
        }
        self.pos += 4;
        Ok(value)
    }

    fn parse_number(&mut self) -> Result<String, JsonError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if matches!(self.peek(), Some(b'0'..=b'9')) {
                    return Err(JsonError::new("leading zero in JSON number"));
                }
            }
            Some(b'1'..=b'9') => {
                self.pos += 1;
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(JsonError::new("invalid JSON number")),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::new("invalid JSON number fraction"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e') | Some(b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+') | Some(b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err(JsonError::new("invalid JSON number exponent"));
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(self.input[start..self.pos].to_string())
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        self.pos += 1; // '['
        let mut items = Vec::new();
        self.skip_whitespace();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonValue::Array(items));
        }
        loop {
            items.push(self.parse_value(depth)?);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonValue::Array(items));
                }
                _ => {
                    return Err(JsonError::new(format!(
                        "expected ',' or ']' at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, JsonError> {
        self.pos += 1; // '{'
        let mut object = JsonObject::new();
        self.skip_whitespace();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonValue::Object(object));
        }
        loop {
            self.skip_whitespace();
            if self.peek() != Some(b'"') {
                return Err(JsonError::new(format!(
                    "expected object key at byte {}",
                    self.pos
                )));
            }
            let key = self.parse_string()?;
            self.skip_whitespace();
            if self.peek() != Some(b':') {
                return Err(JsonError::new(format!("expected ':' at byte {}", self.pos)));
            }
            self.pos += 1;
            let value = self.parse_value(depth)?;
            object.insert(key, value);
            self.skip_whitespace();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonValue::Object(object));
                }
                _ => {
                    return Err(JsonError::new(format!(
                        "expected ',' or '}}' at byte {}",
                        self.pos
                    )));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_serializes_round_trip() {
        let input = r#"{"a":1,"b":[true,false,null,-1.5e2],"c":"line\n嗯😀"}"#;
        let value = JsonValue::parse(input).expect("parse");
        assert_eq!(value.get("a").and_then(JsonValue::as_i64), Some(1));
        assert_eq!(
            value.get("c").and_then(JsonValue::as_str),
            Some("line\n嗯😀")
        );
        let serialized = value.to_json_string();
        assert_eq!(JsonValue::parse(&serialized).unwrap(), value);
    }

    #[test]
    fn parses_unicode_escapes_and_surrogate_pairs() {
        let value = JsonValue::parse(r#""\u4f60\u597d\ud83d\ude00""#).unwrap();
        assert_eq!(value.as_str(), Some("你好😀"));
    }

    #[test]
    fn rejects_invalid_json() {
        for input in [
            "",
            "{",
            "{\"a\":}",
            "{\"a\":1} trailing",
            "[1,]",
            "\"\\ud800\"",
            "01",
            "\"line\nbreak\"",
        ] {
            assert!(JsonValue::parse(input).is_err(), "accepted {input:?}");
        }
    }

    #[test]
    fn serializes_escapes() {
        let value = JsonValue::from("a\"b\\c\n\u{0001}");
        assert_eq!(value.to_json_string(), r#""a\"b\\c\n\u0001""#);
    }
}
